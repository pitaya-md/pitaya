//! Where a link in a note leads, and what opens it.

use std::{cmp::Reverse, ops::Range, rc::Rc};

use gpui::{App, AppContext, Context, Entity, Global, Task, Window};
use markdown::Document;
use markdown_ui::{LinkTarget, OpenLink, Subpath, address_scheme};
use percent_encoding::percent_decode_str;
use ui::{Alert, AlertButton, ButtonRole, Toast, ToastKind, show_alert};
use vault::{Snapshot, VaultPath};

use crate::{
    item::ItemKinds,
    note_view::title,
    open_vault::OpenVault,
    pane::{OpenIn, Pane},
    vault_search::VaultSearch,
    workspace_view::Workspace,
};

/// A file as a link names it, without the heading or the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileLink {
    /// `[[name]]`
    Name(String),
    /// `[text](path)`, seen from the folder of the note. It has no percent codes any more.
    Path(String),
}

/// A place in the vault as a link names it.
pub(crate) struct LinkedPlace {
    /// `None` when the link points into its own note.
    pub file: Option<FileLink>,
    pub subpath: Option<Subpath>,
}

impl LinkedPlace {
    /// `None` for a link that leads out of the vault, and for one to a tag or a footnote.
    pub fn read(target: &LinkTarget) -> Option<Self> {
        if !target.is_in_vault() {
            return None;
        }
        match target {
            LinkTarget::Note { name, subpath } => Some(Self {
                file: (!name.trim().is_empty()).then(|| FileLink::Name(name.clone())),
                subpath: subpath.clone(),
            }),
            LinkTarget::Destination(address) => {
                let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
                let (path, fragment) = match address.split_once('#') {
                    Some((path, fragment)) => (path, Some(fragment)),
                    None => (&**address, None),
                };
                let path = decode(path);
                Some(Self {
                    file: (!path.trim().is_empty()).then_some(FileLink::Path(path)),
                    subpath: fragment.map(|fragment| match fragment.strip_prefix('^') {
                        Some(block) => Subpath::Block(decode(block)),
                        None => Subpath::Heading(decode(fragment)),
                    }),
                })
            }
            LinkTarget::Tag(_) | LinkTarget::Footnote { .. } => None,
        }
    }
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEnd {
    File(VaultPath),
    /// There is no such file, and here a new note would be the one. `None` when it is not a note.
    Missing(Option<VaultPath>),
}

type FindFile = dyn Fn(FileLink, VaultPath, &Entity<OpenVault>, &mut App) -> Task<LinkEnd>;

/// Finds the file that a link in the note at the path leads to. Without one, the name of the file
/// decides.
#[derive(Clone)]
pub struct LinkFinder(pub Rc<FindFile>);

impl Global for LinkFinder {}

/// Finds the file that a link in the note `from` leads to.
pub fn find_link(
    link: FileLink,
    from: VaultPath,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> Task<LinkEnd> {
    match cx.try_global::<LinkFinder>().cloned() {
        Some(LinkFinder(find)) => find(link, from, vault, cx),
        None => {
            let files = vault.read(cx).files().clone();
            cx.background_spawn(async move { find_by_name(&files, &from, &link) })
        }
    }
}

fn find_by_name(files: &Snapshot, from: &VaultPath, link: &FileLink) -> LinkEnd {
    match find_file(files, from, link) {
        Some(path) => LinkEnd::File(path),
        None => LinkEnd::Missing(new_note(from, link)),
    }
}

fn find_file(files: &Snapshot, from: &VaultPath, link: &FileLink) -> Option<VaultPath> {
    let (FileLink::Name(name) | FileLink::Path(name)) = link;
    let is_file = |path: &VaultPath| files.entry(path).is_some_and(|entry| !entry.is_folder());
    if matches!(link, FileLink::Path(_)) {
        let folder = from.parent().unwrap_or_else(VaultPath::root);
        let near = [&folder, &VaultPath::root()]
            .into_iter()
            .flat_map(|folder| [name.clone(), format!("{name}.md")].map(|name| (folder, name)))
            .filter_map(|(folder, name)| folder.resolve(name.trim_start_matches('/')).ok())
            .find(is_file);
        if near.is_some() {
            return near;
        }
    }
    let name = name.trim().replace('\\', "/").to_lowercase();
    let name = name.trim_start_matches("./").trim_start_matches('/');
    let file_name = |path: &str| path.rfind('/').map_or(0, |slash| slash + 1);
    let named = &name[file_name(name)..];
    if named.is_empty() {
        return None;
    }
    let files = files.entries().filter(|entry| !entry.is_folder());
    let found = files.filter_map(|entry| {
        let path = entry.path();
        let lower = path.as_str().to_lowercase();
        // A name without an extension means a note before it means another file.
        let (known, is_note) = match lower.strip_suffix(".md") {
            Some(known) if known.ends_with(named) => (known, true),
            _ => (lower.as_str(), path.is_markdown()),
        };
        if known[file_name(known)..] != *named {
            return None;
        }
        let is_whole = known == name;
        let is_end = known
            .strip_suffix(name)
            .is_some_and(|start| start.ends_with('/'));
        let rank = (Reverse(is_note), Reverse(is_whole), Reverse(is_end));
        Some((rank, path.as_str().len(), path))
    });
    found.min().map(|(.., path)| path.clone())
}

/// Where the note of a link would be that leads nowhere yet.
fn new_note(from: &VaultPath, link: &FileLink) -> Option<VaultPath> {
    let (folder, name) = match link {
        FileLink::Name(name) => (VaultPath::root(), name),
        FileLink::Path(path) => (from.parent().unwrap_or_else(VaultPath::root), path),
    };
    let folder = if name.starts_with('/') {
        VaultPath::root()
    } else {
        folder
    };
    let path = folder.resolve(name.trim().trim_start_matches('/')).ok()?;
    if path.is_root() {
        return None;
    }
    if path.is_markdown() {
        return Some(path);
    }
    let is_other_file = matches!(link, FileLink::Path(_)) && path.split_extension().1.is_some();
    if is_other_file || is_document(&path) {
        return None;
    }
    VaultPath::parse(&format!("{path}.md")).ok()
}

fn is_document(path: &VaultPath) -> bool {
    path.split_extension().1.is_some_and(is_document_kind)
}

/// Whether the system shows a file with this extension and never runs it.
pub(crate) fn is_document_kind(extension: &str) -> bool {
    const DOCUMENTS: &[&str] = &[
        "avif", "bmp", "doc", "docx", "epub", "flac", "gif", "heic", "jpeg", "jpg", "key", "m4a",
        "m4v", "mkv", "mov", "mp3", "mp4", "numbers", "odp", "ods", "odt", "ogg", "pages", "pdf",
        "png", "ppt", "pptx", "rtf", "svg", "tiff", "wav", "webm", "webp", "xls", "xlsx",
    ];
    let mut documents = DOCUMENTS.iter();
    documents.any(|document| extension.eq_ignore_ascii_case(document))
}

/// The place that `subpath` names in a note.
pub(crate) fn find_place(text: &str, subpath: &Subpath) -> Option<Range<usize>> {
    let document = Document::parse(text).ok()?;
    let start = match subpath {
        Subpath::Heading(heading) => {
            // `#One#Two` is a heading below another one.
            let heading = heading.rsplit('#').next().unwrap_or(heading).trim();
            let is_equal = |known: &str| known.trim().to_lowercase() == heading.to_lowercase();
            let slug = slug(heading);
            let find = |matches: &dyn Fn(&str) -> bool| {
                let mut headings = document.headings();
                headings.find_map(|heading| {
                    let is_found = matches(&text[heading.resolve(heading.text)]);
                    is_found.then(|| heading.resolve(heading.span).start)
                })
            };
            find(&is_equal).or_else(|| {
                let is_like = |known: &str| !slug.is_empty() && self::slug(known) == slug;
                find(&is_like)
            })?
        }
        Subpath::Block(id) => {
            let mut blocks = document.block_ids();
            let block = blocks.find(|block| text[block.id.clone()].eq_ignore_ascii_case(id))?;
            block.target.start
        }
    };
    Some(start..start)
}

/// A heading as Markdown links write it: `Next steps!` is `next-steps`.
fn slug(heading: &str) -> String {
    let words = heading.split(|letter: char| !letter.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_lowercase()
}

impl Workspace {
    /// Follows a link in the note `from`, from the pane that shows it.
    pub fn open_link(
        &mut self,
        from: VaultPath,
        link: OpenLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_pane_of(&from, window, cx);
        self.open_link_here(from, link, window, cx);
    }

    /// Follows a link in the note `from`, from the active pane.
    pub fn open_link_here(
        &mut self,
        from: VaultPath,
        OpenLink { target, in_new_tab }: OpenLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = match in_new_tab {
            true => OpenIn::NewTab,
            false => OpenIn::ActiveTab,
        };
        match target {
            LinkTarget::Tag(tag) => {
                self.show_panel(VaultSearch::ID, window, cx);
                if let Some(search) = self.panel::<VaultSearch>() {
                    search.update(cx, |search, cx| search.set_query(&format!("tag:{tag}"), cx));
                }
            }
            LinkTarget::Destination(address) if address.starts_with("//") => {
                cx.open_url(&format!("https:{address}"));
            }
            LinkTarget::Destination(address)
                if let Some(scheme) = address_scheme(&address).map(str::to_ascii_lowercase) =>
            {
                self.open_address(&scheme, address, window, cx);
            }
            LinkTarget::Note { .. } | LinkTarget::Destination(_) => {
                let Some(LinkedPlace { file, subpath }) = LinkedPlace::read(&target) else {
                    return;
                };
                match file {
                    None => self.open_at(from, subpath, place, window, cx),
                    Some(file) => self.follow(from, file, subpath, place, window, cx),
                }
            }
            // The view of the note goes there itself.
            LinkTarget::Footnote { .. } => {}
        }
    }

    /// Makes the pane active that shows a note, unless the active one shows it too.
    fn enter_pane_of(&mut self, note: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let shows_note = |pane: &Entity<Pane>| pane.read(cx).active_path() == Some(note);
        if shows_note(self.pane()) {
            return;
        }
        let pane = self.panes().find(|pane| shows_note(pane)).cloned();
        if let Some(pane) = pane {
            self.enter_pane(&pane, window, cx);
        }
    }

    fn open_address(
        &self,
        scheme: &str,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match scheme {
            "http" | "https" | "mailto" => cx.open_url(&address),
            // These can run a program.
            "file" | "javascript" | "data" | "vbscript" => {
                let toast = Toast::new(ToastKind::Info, "This link was not opened")
                    .description("It leads to a file outside the vault or to a script.");
                self.show_toast(toast, cx);
            }
            _ => {
                let alert = Alert {
                    title: "Open this link in another app?".into(),
                    message: address.clone().into(),
                    buttons: vec![
                        AlertButton {
                            label: "Open".into(),
                            role: ButtonRole::Default,
                        },
                        AlertButton {
                            label: "Cancel".into(),
                            role: ButtonRole::Cancel,
                        },
                    ],
                };
                let answer = show_alert(&alert, window, cx);
                cx.spawn(async move |_, cx| {
                    if answer.await == Some(0) {
                        cx.update(|cx| cx.open_url(&address));
                    }
                })
                .detach();
            }
        }
    }

    fn follow(
        &self,
        from: VaultPath,
        link: FileLink,
        subpath: Option<Subpath>,
        place: OpenIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (FileLink::Name(name) | FileLink::Path(name)) = link.clone();
        let found = find_link(link, from, self.vault(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |this, window, cx| match found {
                LinkEnd::File(path) => this.open_at(path, subpath, place, window, cx),
                LinkEnd::Missing(Some(path)) => this.offer_note(path, place, window, cx),
                LinkEnd::Missing(None) => {
                    let toast =
                        Toast::new(ToastKind::Info, format!("“{name}” is not in the vault"));
                    this.show_toast(toast, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks before it makes the note that a link names.
    fn offer_note(
        &self,
        path: VaultPath,
        place: OpenIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let alert = Alert {
            title: format!("Create “{}”?", title(&path)).into(),
            message: "There is no note with this name yet.".into(),
            buttons: vec![
                AlertButton {
                    label: "Create Note".into(),
                    role: ButtonRole::Default,
                },
                AlertButton {
                    label: "Cancel".into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&alert, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Some(0) {
                this.update_in(cx, |this, window, cx| {
                    this.create_note(place, path, window, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    /// Shows a file of the vault, and the place in it.
    fn open_at(
        &mut self,
        path: VaultPath,
        subpath: Option<Subpath>,
        place: OpenIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ItemKinds::for_path(&path, self.vault(), cx).is_none() && !is_document(&path) {
            // The system could run it.
            let location = self.vault().read(cx).vault().location_of(&path);
            return cx.reveal_path(&location);
        }
        let Some(subpath) = subpath else {
            return self.open_path_in(place, path, None, window, cx);
        };
        if !path.is_markdown() {
            let (Subpath::Heading(subpath) | Subpath::Block(subpath)) = subpath;
            return self.open_subpath(path, subpath, place, window, cx);
        }
        let document = self
            .vault()
            .update(cx, |vault, cx| vault.open_document(&path, cx));
        cx.spawn_in(window, async move |this, cx| {
            // It stays open until the tab has it, with the text that is not saved yet.
            let document = document.await.ok();
            let text = document.as_ref().map(|document| {
                document.read_with(cx, |document, cx| document.buffer().read(cx).snapshot())
            });
            let range = cx
                .background_spawn(async move { find_place(&text?.to_string(), &subpath) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.open_path_in(place, path, range, window, cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn path(path: &str) -> VaultPath {
        VaultPath::parse(path).unwrap()
    }

    #[test]
    fn a_link_finds_its_file_as_in_the_other_apps() {
        let folder = tempfile::tempdir().unwrap();
        for file in [
            "a/b/Note.md",
            "a/Note.md",
            "c/Other Note.md",
            "c/picture.png",
            "c/v1.2.md",
            "run.command",
            "x/Deep.md",
            "x/y/Deep.md",
        ] {
            let location = folder.path().join(file);
            std::fs::create_dir_all(location.parent().unwrap()).unwrap();
            std::fs::write(location, "").unwrap();
        }
        let (vault, _) = vault::Vault::open(folder.path()).unwrap();
        let files = vault.snapshot();
        let from = path("x/y/from.md");
        let name = |name: &str| {
            let found = find_file(&files, &from, &FileLink::Name(name.into()));
            found.map(|path| path.to_string())
        };
        let near = |near: &str| {
            let found = find_file(&files, &from, &FileLink::Path(near.into()));
            found.map(|path| path.to_string())
        };
        assert_eq!(name("note").as_deref(), Some("a/Note.md"));
        assert_eq!(name("b/Note").as_deref(), Some("a/b/Note.md"));
        assert_eq!(name("gone/note.md").as_deref(), Some("a/Note.md"));
        assert_eq!(name("picture.png").as_deref(), Some("c/picture.png"));
        assert_eq!(name("v1.2").as_deref(), Some("c/v1.2.md"));
        assert_eq!(name("Deep").as_deref(), Some("x/Deep.md"));
        assert_eq!(name("ote"), None);
        assert_eq!(name(" "), None);
        assert_eq!(near("Deep").as_deref(), Some("x/y/Deep.md"));
        assert_eq!(near("../Deep.md").as_deref(), Some("x/Deep.md"));
        assert_eq!(near("/c/v1.2.md").as_deref(), Some("c/v1.2.md"));
        assert_eq!(near("../../../../etc/hosts"), None);
    }

    #[test]
    fn a_new_note_goes_where_the_link_says() {
        let from = path("x/from.md");
        let name = |name: &str| new_note(&from, &FileLink::Name(name.into()));
        let near = |near: &str| new_note(&from, &FileLink::Path(near.into()));
        assert_eq!(name("Idea"), Some(path("Idea.md")));
        assert_eq!(name("Ideas/v1.2"), Some(path("Ideas/v1.2.md")));
        assert_eq!(name("scan.pdf"), None);
        assert_eq!(near("Idea"), Some(path("x/Idea.md")));
        assert_eq!(near("/Idea.md"), Some(path("Idea.md")));
        assert_eq!(near("run.command"), None);
        assert_eq!(name("../out"), None);
    }
}
