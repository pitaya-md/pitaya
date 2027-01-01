use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use vault::VaultPath;

use crate::{
    Link, LinkSyntax, Note, Snapshot,
    file_ids::FileIds,
    snapshot::{File, FileId},
    spelling::wiki_target,
    target::{Target, property_key, split_destination},
};

/// The links of one note to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlinks<'a> {
    pub source: &'a VaultPath,
    pub links: Vec<Link<'a>>,
}

/// Links to a note that does not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingNote<'a> {
    /// The target as one of the links has it.
    pub target: &'a str,
    /// The notes with such a link, by path.
    pub sources: Vec<&'a VaultPath>,
}

/// A link to a note that does not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingLink<'a> {
    pub link: Link<'a>,
    /// Where a new note makes the link right.
    pub path: VaultPath,
}

impl Snapshot {
    /// The file that a link in the note at `source` leads to, or nothing when it does not exist.
    pub fn follow(&self, link: &Link<'_>, source: &VaultPath) -> Option<&VaultPath> {
        self.follow_target(link.syntax, link.target, source)
    }

    /// The file that `[[text]]` leads to. The text can have a heading or a block after `#`.
    pub fn follow_wiki_link(&self, text: &str, source: &VaultPath) -> Option<&VaultPath> {
        let target = text.split_once('#').map_or(text, |(target, _)| target);
        self.follow_target(LinkSyntax::Wiki, target, source)
    }

    /// The file that `[text](destination)` leads to. The destination has no backslash escapes. A
    /// web address leads to no file.
    pub fn follow_destination(&self, destination: &str, source: &VaultPath) -> Option<&VaultPath> {
        let (target, _) = split_destination(destination)?;
        self.follow_target(LinkSyntax::Markdown, &target, source)
    }

    /// The file that `[text](path)` leads to, when the path has no percent codes and no fragment
    /// any more. A `%` or a `#` in it belongs to the name.
    pub fn follow_path(&self, path: &str, source: &VaultPath) -> Option<&VaultPath> {
        self.follow_target(LinkSyntax::Markdown, path, source)
    }

    /// Whether `[text](destination)` names a file that does not exist. A web address names none.
    pub fn is_missing_destination(&self, destination: &str, source: &VaultPath) -> bool {
        split_destination(destination).is_some_and(|(target, _)| {
            self.follow_target(LinkSyntax::Markdown, &target, source)
                .is_none()
        })
    }

    fn follow_target(
        &self,
        syntax: LinkSyntax,
        target: &str,
        source: &VaultPath,
    ) -> Option<&VaultPath> {
        let id = match target.trim() {
            "" => self.id(source)?,
            target => self.resolve(&Target::of(syntax, target, source)?)?.file,
        };
        Some(&self.file(id)?.path)
    }

    /// The links to a file from other notes, by the path of the note.
    pub fn backlinks(&self, path: &VaultPath) -> Vec<Backlinks<'_>> {
        let Some((id, file)) = self.id(path).and_then(|id| Some((id, self.file(id)?))) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for source in self.sources_of(id, file) {
            let Some((source, note)) = self
                .file(source)
                .filter(|_| source != id)
                .and_then(|source| Some((&source.path, source.note()?)))
            else {
                continue;
            };
            let links = note.links().filter(|link| {
                Target::of(link.syntax, link.target, source).is_some_and(|target| {
                    self.resolve(&target).is_some_and(|found| found.file == id)
                })
            });
            found.push(Backlinks {
                source,
                links: links.collect(),
            });
        }
        found.sort_by(|left, right| {
            (self.collation).compare_natural(left.source.as_str(), right.source.as_str())
        });
        found
    }

    /// Every file that links lead to, with the notes that have them. A file comes once for each way
    /// in which links name it, and a note can link to itself.
    pub fn linked_files(
        &self,
    ) -> impl Iterator<Item = (&VaultPath, impl Iterator<Item = &VaultPath>)> {
        self.links.iter().filter_map(|(target, sources)| {
            let file = self.file(self.resolve(target)?.file)?;
            let sources = sources.iter().filter_map(|source| self.file(*source));
            Some((&file.path, sources.map(|source| &source.path)))
        })
    }

    fn sources_of(&self, id: FileId, file: &File) -> BTreeSet<FileId> {
        self.targets_named(file.name())
            .filter(|(target, _)| self.resolve(target).is_some_and(|found| found.file == id))
            .flat_map(|(_, sources)| sources.iter().copied())
            .collect()
    }

    /// The targets that can lead to a file with this name, and the notes that have them.
    pub(crate) fn targets_named(&self, name: &str) -> impl Iterator<Item = (&Target, &FileIds)> {
        self.links
            .range(Target::first_with(name)..)
            .take_while(move |(target, _)| target.name() == name)
    }

    /// Everything that notes link to and that does not exist, by the target.
    pub fn missing_notes(&self) -> Vec<MissingNote<'_>> {
        let mut missing: BTreeMap<&str, BTreeSet<FileId>> = BTreeMap::new();
        for (target, sources) in &self.links {
            if self.resolve(target).is_none() {
                missing.entry(&target.path).or_default().extend(&**sources);
            }
        }
        let missing = missing.into_iter().filter_map(|(path, sources)| {
            let sources = self.paths_of(sources);
            let first = sources.first()?;
            let link = self.note(first)?.links().find(|link| {
                Target::of(link.syntax, link.target, first)
                    .is_some_and(|target| *target.path == *path)
            })?;
            Some(MissingNote {
                target: link.target,
                sources,
            })
        });
        missing.collect()
    }

    /// The links of one note to notes that do not exist, each target once.
    pub fn missing_links(&self, source: &VaultPath) -> Vec<MissingLink<'_>> {
        let links = self.note(source).into_iter().flat_map(|note| note.links());
        let mut seen = BTreeSet::new();
        let missing = links.filter_map(|link| {
            let target = Target::of(link.syntax, link.target, source)?;
            if self.resolve(&target).is_some() || link.is_embed {
                return None;
            }
            let path = new_note_path(link.syntax, link.target, source)?;
            seen.insert(target.path)
                .then_some(MissingLink { link, path })
        });
        missing.collect()
    }

    /// The shortest text for `[[text]]` that leads to a file, or nothing when its name has
    /// characters that end a wikilink.
    pub fn link_text(&self, path: &VaultPath) -> Option<String> {
        wiki_target(self, self.id(path)?, 1, "", !path.is_markdown())
    }

    /// The notes that have a property, with any case of the key, by path.
    pub fn notes_with_property(&self, key: &str) -> Vec<(&VaultPath, &Arc<Note>)> {
        let notes = self.properties.get(&*property_key(key));
        let paths = self.paths_of(notes.into_iter().flat_map(|notes| notes.iter().copied()));
        paths
            .into_iter()
            .filter_map(|path| Some((path, self.note(path)?)))
            .collect()
    }

    /// The notes that mention a person with `@[[name]]`, by path.
    pub fn notes_mentioning(&self, name: &str) -> Vec<&VaultPath> {
        let notes = self.mentions.get(name);
        self.paths_of(notes.into_iter().flat_map(|notes| notes.iter().copied()))
    }
}

/// Where a new note makes a link right that leads nowhere, or nothing when the link does not name a
/// note. The target is as [`Link::target`] has it.
///
/// A wikilink names a note from the root of the vault, as in the TypeScript apps, and a Markdown
/// link from the folder of its note.
pub fn new_note_path(syntax: LinkSyntax, target: &str, source: &VaultPath) -> Option<VaultPath> {
    let target = target.trim().replace('\\', "/");
    let is_from_root = syntax == LinkSyntax::Wiki || target.starts_with('/');
    let folder = match is_from_root {
        true => VaultPath::root(),
        false => source.parent()?,
    };
    let path = folder.resolve(target.trim_start_matches('/')).ok()?;
    if path.is_root() {
        return None;
    }
    if path.is_markdown() {
        return Some(path);
    }
    let is_other_file = match (syntax, path.split_extension().1) {
        (_, None) => false,
        (LinkSyntax::Wiki, Some(extension)) => is_file_kind(extension),
        (LinkSyntax::Markdown | LinkSyntax::Definition, Some(_)) => true,
    };
    if is_other_file {
        return None;
    }
    VaultPath::parse(&format!("{path}.md")).ok()
}

/// `[[Node.js]]` and `[[v1.2]]` name notes, but `[[scan.pdf]]` names a file.
fn is_file_kind(extension: &str) -> bool {
    const KINDS: &[&str] = &[
        "avif", "bmp", "doc", "docx", "epub", "flac", "gif", "heic", "jpeg", "jpg", "key", "m4a",
        "m4v", "mkv", "mov", "mp3", "mp4", "numbers", "odp", "ods", "odt", "ogg", "pages", "pdf",
        "png", "ppt", "pptx", "rtf", "svg", "tiff", "wav", "webm", "webp", "xls", "xlsx",
    ];
    KINDS
        .iter()
        .any(|kind| extension.eq_ignore_ascii_case(kind))
}
