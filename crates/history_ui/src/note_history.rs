use std::{rc::Rc, sync::Arc, time::SystemTime};

use gpui::{
    AnyElement, App, AppContext, AsyncApp, ClipboardItem, Context, DismissEvent, Div, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, SharedString, Styled, Subscription, Task, WeakEntity, Window, div, px,
};
use jiff::Zoned;
use language::{Text, tr};
use markdown::{Patch, Replacement};
use note_edit::{EditError, edit_note};
use row_list::{Row, RowList, RowListEvent};
use text_changes::Changes;
use ui::{
    Button, ButtonVariant, IconName, ModalKind, SegmentedControl, Spinner, ThemeContext, Tooltip,
    rems_from_px,
};
use vault::{FileName, NoteVersion, Revision, Vault, VaultPath, VersionHash, VersionReason};
use workspace::{Document, OpenVault, Workspace, note_title};

use crate::{
    RemoteHistory, RemoteVersion, RemoteVersions,
    change_list::ChangeList,
    days::{day_name, local},
    dialog::{ListDialog, Page, message, sheet},
    note_preview::NotePreview,
    rail_row::{Dot, RailRow},
    timeline::{Version, VersionKey, timeline},
};

const ROW_HEIGHT: Pixels = px(56.);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Changes,
    Text,
}

/// The earlier texts of a note, on this computer and on the server, with what changed in each.
pub struct NoteHistory {
    note: VaultPath,
    workspace: WeakEntity<Workspace>,
    /// Keeps the note open, so that a restored text can be undone in its editor.
    document: Option<Entity<Document>>,
    current: Arc<str>,
    local: Vec<NoteVersion>,
    remote: Vec<RemoteVersion>,
    remote_source: Option<Arc<dyn RemoteVersions>>,
    /// Why the list does not have the versions of the server.
    remote_problem: Option<SharedString>,
    versions: Vec<Version>,
    /// Whether the list had more than the current text before its rows last changed.
    had_choice: bool,
    is_loading: bool,
    list: Entity<RowList<RailRow<VersionKey>>>,
    mode: Mode,
    shown: Option<Shown>,
    is_restoring: bool,
    focus: FocusHandle,
    loading: Task<()>,
    asking: Task<()>,
    opening: Task<()>,
    _list_events: [Subscription; 2],
}

struct Shown {
    version: Version,
    /// The one before it, which the changes are compared with.
    before: Option<VersionKey>,
    content: Content,
}

enum Content {
    Loading,
    Failed(SharedString),
    Text {
        text: Arc<str>,
        /// Nothing for the first version, which has none before it.
        changes: Option<ChangeList>,
        preview: Entity<NotePreview>,
    },
}

impl NoteHistory {
    /// Shows the history of the note that a command is about.
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let target = workspace.target(window, cx);
        let Some(note) = target.filter(VaultPath::is_markdown) else {
            return;
        };
        Self::show(note, workspace, window, cx);
    }

    pub fn show(
        note: VaultPath,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let (this, open) = (cx.weak_entity(), workspace.vault().clone());
        let view = cx.new(|cx| Self::new(note, this, &open, window, cx));
        let list = view.read(cx).list.clone();
        workspace.open_modal(ModalKind::Dialog, tr!("Version history"), view, window, cx);
        window.focus(&list.focus_handle(cx), cx);
    }

    fn new(
        note: VaultPath,
        workspace: WeakEntity<Workspace>,
        open: &Entity<OpenVault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|cx| {
            RowList::new(tr!("Versions"), cx)
                .with_row_height(cx.theme().metrics.scaled(ROW_HEIGHT))
                .beside_content()
        });
        let list_events = [
            cx.observe_in(&list, window, |this, _, window, cx| {
                this.follow_selection(window, cx);
            }),
            cx.subscribe(&list, |_, _, event, cx| {
                if matches!(event, RowListEvent::Left) {
                    cx.emit(DismissEvent);
                }
            }),
        ];
        let remote_source = RemoteHistory::of(open, cx);
        let mut this = Self {
            note,
            workspace,
            document: None,
            current: "".into(),
            local: Vec::new(),
            remote: Vec::new(),
            remote_source,
            remote_problem: None,
            versions: Vec::new(),
            had_choice: false,
            is_loading: true,
            list,
            mode: Mode::Changes,
            shown: None,
            is_restoring: false,
            focus: cx.focus_handle(),
            loading: Task::ready(()),
            asking: Task::ready(()),
            opening: Task::ready(()),
            _list_events: list_events,
        };
        this.load(open, cx);
        this
    }

    fn load(&mut self, open: &Entity<OpenVault>, cx: &mut Context<Self>) {
        let document = open.update(cx, |open, cx| open.open_document(&self.note, cx));
        let note = self.note.clone();
        let local = open
            .read(cx)
            .run(move |vault: &Vault| vault.versions(&note), cx);
        self.loading = cx.spawn(async move |this, cx| {
            let (document, local) = (document.await, local.await);
            this.update(cx, |this, cx| {
                this.is_loading = false;
                cx.notify();
                match document {
                    Ok(document) => {
                        let text = document.read(cx).buffer().read(cx).snapshot();
                        this.current = text.to_string().into();
                        this.document = Some(document);
                    }
                    Err(error) => {
                        return this.fail(tr!("The note could not be read").as_str(), &error, cx);
                    }
                }
                match local {
                    Ok(local) => this.local = local,
                    Err(error) => {
                        this.fail(tr!("The versions could not be read").as_str(), &error, cx)
                    }
                }
                this.show_rows(cx);
                this.ask_remote(cx);
            })
            .ok();
        });
    }

    fn ask_remote(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.remote_source.clone() else {
            return;
        };
        let note = self.note.clone();
        let answer = cx.background_spawn(async move { source.versions(&note) });
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                match answer {
                    Ok(remote) => this.remote = remote,
                    Err(error) => {
                        log::warn!("the server gave no versions of {}: {error}", this.note);
                        this.remote_problem = Some(tr!("The server's versions are missing").into());
                    }
                }
                this.show_rows(cx);
            })
            .ok();
        });
    }

    fn fail(&self, title: &str, error: &dyn std::fmt::Display, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.report(title, error, cx))
            .ok();
    }

    fn show_rows(&mut self, cx: &mut Context<Self>) {
        let current = VersionHash::from(Revision::of(self.current.as_bytes()));
        self.had_choice = self.versions.len() > 1;
        self.versions = timeline(&self.local, &self.remote, &current);
        let today = Zoned::now().date();
        let mut last_day = None;
        let mut rows = Vec::new();
        for (index, version) in self.versions.iter().enumerate() {
            let day = match (version, version.saved()) {
                (Version::Current, _) => tr!("Today").to_string(),
                (_, Some(saved)) => day_name(local(saved).date(), today),
                (_, None) => tr!("Earlier").to_string(),
            };
            if last_day.as_ref() != Some(&day) {
                rows.push(RailRow::Title(day.clone().into()));
                last_day = Some(day);
            }
            rows.push(RailRow::Item {
                key: version.key(),
                name: title(version).into(),
                time: version.saved().map(clock).unwrap_or_default().into(),
                detail: origin(version).into(),
                dot: Some(Dot {
                    is_now: *version == Version::Current,
                    is_last: index + 1 == self.versions.len(),
                }),
            });
        }
        let selected = self.version_to_select().map(Version::key);
        self.list.update(cx, |list, cx| {
            list.set_rows(rows, "", cx);
            if let Some(selected) = selected {
                list.select_key(&selected, cx);
            }
        });
        cx.notify();
    }

    /// The version that shows already, or the latest earlier one. While only the current text was
    /// there, nobody chose it.
    fn version_to_select(&self) -> Option<&Version> {
        let shown = self.shown.as_ref().map(|shown| &shown.version);
        let shown = shown.filter(|shown| self.had_choice || **shown != Version::Current);
        let same = shown.and_then(|shown| {
            let mut versions = self.versions.iter();
            let same_key = versions.find(|version| version.key() == shown.key());
            same_key.or_else(|| {
                self.versions
                    .iter()
                    .find(|version| version.has_text_of(shown))
            })
        });
        same.or(self.versions.get(1)).or(self.versions.first())
    }

    fn follow_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.list.read(cx).selected().and_then(Row::key);
        let index = self
            .versions
            .iter()
            .position(|version| Some(version.key()) == selected);
        let Some(index) = index else {
            return;
        };
        let version = self.versions[index].clone();
        let before_it = self.versions.get(index + 1).map(Version::key);
        let is_shown = self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.version == version && shown.before == before_it);
        if is_shown {
            return;
        }
        let read = self.read(&version, cx);
        let before = self
            .versions
            .get(index + 1)
            .map(|before| self.read(before, cx));
        self.shown = Some(Shown {
            version,
            before: before_it,
            content: Content::Loading,
        });
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let texts = async {
                let text = read.await?;
                let before = match before {
                    Some(before) => Some(before.await?),
                    None => None,
                };
                Ok::<_, anyhow::Error>((text, before))
            };
            let compared = match texts.await {
                Ok((text, before)) => {
                    let compare = cx.background_spawn(async move {
                        let changes = before.map(|before| Changes::between(&before, &text));
                        (text, changes)
                    });
                    Ok(compare.await)
                }
                Err(error) => Err(error),
            };
            this.update_in(cx, |this, window, cx| {
                let content = match compared {
                    Ok((text, changes)) => {
                        let preview = cx.new(|cx| NotePreview::new(&text, true, window, cx));
                        Content::Text {
                            text,
                            changes: changes.map(ChangeList::new),
                            preview,
                        }
                    }
                    Err(error) => {
                        Content::Failed(tr!("This version could not be read: {error}").into())
                    }
                };
                if let Some(shown) = &mut this.shown {
                    shown.content = content;
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn read(&self, version: &Version, cx: &App) -> Task<anyhow::Result<Arc<str>>> {
        let note = self.note.clone();
        match version {
            Version::Current => Task::ready(Ok(self.current.clone())),
            Version::Local(version) => {
                let id = version.id.clone();
                let Some(workspace) = self.workspace.upgrade() else {
                    return Task::ready(Err(anyhow::anyhow!(tr!("the vault was closed"))));
                };
                let vault = workspace.read(cx).vault().read(cx).vault().clone();
                cx.background_spawn(async move { Ok(vault.read_version(&note, &id)?.into()) })
            }
            Version::Remote(version) => {
                let (source, number) = (self.remote_source.clone(), version.number);
                cx.background_spawn(async move {
                    let source = source.ok_or_else(|| anyhow::anyhow!(tr!("sync is off")))?;
                    Ok(source.read(&note, number)?.into())
                })
            }
        }
    }

    /// The text of the selected version, unless it is the one that the note has now.
    fn earlier_text(&self) -> Option<Arc<str>> {
        let shown = self.shown.as_ref()?;
        match &shown.content {
            Content::Text { text, .. } if shown.version != Version::Current => Some(text.clone()),
            _ => None,
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(text), Some(workspace)) = (self.earlier_text(), self.workspace.upgrade()) else {
            return;
        };
        if self.is_restoring {
            return;
        }
        self.is_restoring = true;
        let (note, open) = (self.note.clone(), workspace.read(cx).vault().clone());
        cx.spawn_in(window, async move |this, cx| {
            let restored = restore_text(&open, &note, text, cx).await;
            this.update_in(cx, |this, window, cx| {
                this.is_restoring = false;
                if let Err(error) = restored {
                    return this.fail(tr!("The version was not restored").as_str(), &error, cx);
                }
                workspace.update(cx, |workspace, cx| {
                    workspace.open_path(note, None, window, cx)
                });
                cx.emit(DismissEvent);
            })
            .ok();
        })
        .detach();
    }

    /// Makes a new note of the selected version.
    fn open_as_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(text), Some(workspace)) = (self.earlier_text(), self.workspace.upgrade()) else {
            return;
        };
        let name = tr!(
            "{name} (earlier version)",
            name = self.note.split_extension().0
        );
        let Ok(name) = FileName::parse(&format!("{name}.md")) else {
            return;
        };
        let folder = self.note.parent().unwrap_or_else(VaultPath::root);
        let (note, copy) = (self.note.clone(), folder.join(&name));
        let vault = workspace.read(cx).vault().read(cx);
        let made = vault.run(
            move |vault| {
                let draft = vault.keep_draft(&note, None, text.as_bytes())?;
                vault.restore_recovered(&draft, &copy)
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            this.update_in(cx, |this, window, cx| match made {
                Ok(saved) => {
                    workspace.update(cx, |workspace, cx| {
                        workspace.open_path(saved.path, None, window, cx);
                    });
                    cx.emit(DismissEvent);
                }
                Err(error) => this.fail(tr!("The copy was not made").as_str(), &error, cx),
            })
            .ok();
        })
        .detach();
    }

    fn page(&self, shown: &Shown, cx: &Context<Self>) -> Page {
        let has_changes = matches!(
            shown.content,
            Content::Text {
                changes: Some(_),
                ..
            }
        );
        let choice = has_changes.then(|| {
            let this = cx.weak_entity();
            let selected = usize::from(self.mode == Mode::Text);
            SegmentedControl::new(
                "mode",
                tr!("What to show"),
                [tr!("Changes"), tr!("Full Note")],
                selected,
            )
            .on_select(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.mode = if index == 0 {
                        Mode::Changes
                    } else {
                        Mode::Text
                    };
                    cx.notify();
                })
                .ok();
            })
            .into_any_element()
        });
        let saved = shown.version.saved().map(|saved| {
            let day = day_name(local(saved).date(), Zoned::now().date());
            format!("{day}, {}", clock(saved))
        });
        let about: Vec<_> = std::iter::once(origin(&shown.version))
            .chain(saved)
            .collect();
        Page {
            title: title(&shown.version).into(),
            about: about.join(" · ").into(),
            choice,
            content: self.content(shown, cx),
            footer: self.footer(cx),
        }
    }

    fn content(&self, shown: &Shown, cx: &App) -> AnyElement {
        match &shown.content {
            Content::Loading => {
                Spinner::new("reading", tr!("Reading the version")).into_any_element()
            }
            Content::Failed(reason) => message(reason.clone(), cx),
            Content::Text {
                changes: Some(changes),
                ..
            } if self.mode == Mode::Changes => sheet(cx)
                .max_h_full()
                .flex()
                .flex_col()
                .child(changes.view(tr!("The text is the same as in the version before.")))
                .into_any_element(),
            Content::Text { preview, .. } => sheet(cx)
                .debug_selector(|| "history.text".into())
                .size_full()
                .child(preview.clone())
                .into_any_element(),
        }
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let text = self.earlier_text();
        let is_disabled = text.is_none() || self.is_restoring;
        let button = |id: &'static str, label: Text, icon| {
            Button::new(id, label).icon(icon).disabled(is_disabled)
        };
        let copy = button("copy", tr!("Copy Text"), IconName::Copy)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, _, cx| {
                if let Some(text) = &text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                }
            });
        let as_note = button("as-note", tr!("Open as Copy"), IconName::ExternalLink)
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|this, _, window, cx| this.open_as_copy(window, cx)));
        let keeps = tr!("The text that the note has now stays as a version");
        let restore = button("restore", tr!("Restore This Version"), IconName::History)
            .tooltip(Tooltip::new(keeps))
            .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx)));
        div()
            .justify_end()
            .child(copy)
            .child(
                div()
                    .debug_selector(|| "history.copy".into())
                    .child(as_note),
            )
            .child(
                div()
                    .debug_selector(|| "history.restore".into())
                    .child(restore),
            )
    }

    fn below_list(&self, cx: &App) -> Option<AnyElement> {
        if self.is_loading {
            return Some(Spinner::new("loading", tr!("Reading the versions")).into_any_element());
        }
        let text = match &self.remote_problem {
            Some(problem) => problem.clone(),
            None if self.versions.len() == 1 => {
                tr!("Earlier versions stand here when the text changes.").into()
            }
            None => return None,
        };
        let theme = cx.theme();
        let text = div()
            .text_size(theme.metrics.font_size - px(1.))
            .text_color(theme.colors.text_muted)
            .child(text);
        Some(text.into_any_element())
    }
}

/// Gives a note another text as an edit that can be undone. The text that it had stays as a version.
async fn restore_text(
    open: &Entity<OpenVault>,
    note: &VaultPath,
    text: Arc<str>,
    cx: &mut AsyncApp,
) -> Result<(), EditError<vault::Error>> {
    let vault = open.read_with(cx, |open, _| open.vault().clone());
    let place = note.clone();
    let plan = move |current: &str| {
        if *current == *text {
            return Ok((Patch::default(), ()));
        }
        vault.keep_version(&place, current, VersionReason::Restore)?;
        let whole = Replacement {
            range: 0..current.len(),
            text: text.to_string(),
        };
        Ok((Patch::new([whole]).unwrap_or_default(), ()))
    };
    edit_note(open, note, plan, cx).await
}

fn clock(time: SystemTime) -> String {
    local(time).strftime("%H:%M").to_string()
}

fn title(version: &Version) -> String {
    match version {
        Version::Current => tr!("Current Version").to_string(),
        Version::Local(_) => tr!("Earlier Version").to_string(),
        Version::Remote(version) => tr!("Version {number}", number = version.number),
    }
}

/// Where a version is from.
fn origin(version: &Version) -> String {
    match version {
        Version::Current | Version::Local(_) => tr!("This computer").to_string(),
        Version::Remote(version) => {
            let known = [version.author.as_deref(), version.device.as_deref()];
            let known: Vec<_> = known.into_iter().flatten().collect();
            match known.is_empty() {
                true => tr!("Server").to_string(),
                false => known.join(" · "),
            }
        }
    }
}

impl EventEmitter<DismissEvent> for NoteHistory {}

impl Focusable for NoteHistory {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NoteHistory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let rail = div()
            .p(rems_from_px(8.))
            .pb(rems_from_px(12.))
            .child(div().flex_1().min_h_0().child(self.list.clone()))
            .children(
                self.below_list(cx)
                    .map(|below| div().px(rems_from_px(8.)).child(below)),
            );
        let dialog = ListDialog {
            title: tr!("Version History"),
            detail: Some(note_title(&self.note).to_owned().into()),
            rail,
            page: self.shown.as_ref().map(|shown| self.page(shown, cx)),
            on_close: Rc::new(move |_, cx| {
                this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
            }),
        };
        dialog
            .view(window, cx)
            .track_focus(&self.focus)
            .debug_selector(|| "note-history".into())
    }
}
