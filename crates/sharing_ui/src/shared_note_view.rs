use std::{fs, path::Path, sync::Arc};

use anyhow::Result;
use formula_ui::Formulas;
use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, Global, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    Resource, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity,
    Window, div,
};
use language::{Text, tr};
use markdown_ui::ReadingText;
use settings_ui::{SettingsRow, SettingsSection};
use sync_client::{Error, SharedPageLink};
use sync_ui::{SyncAccount, SyncServices, form::button, sentence};
use tempfile::TempDir;
use ui::{
    Alert, AlertButton, ButtonRole, Label, ModalKind, Spinner, TextField, TextFieldEvent,
    ThemeContext, Tone, rems_from_px, show_alert,
};
use workspace::{AppLink, AppLinkKind, AppLinkKinds, IdTaken, Shell, Workspace};

use crate::{dialog, shared_note::SharedNote};

const LABEL: Text = tr!("Public note");
const WIDTH: f32 = 720.;
const HEIGHT: f32 = 480.;
/// Above the decorations of the text itself.
const FORMULA_LAYER: i32 = 1;

/// The link that opened the app while no vault was open.
#[derive(Default)]
struct WaitingLink(Option<SharedPageLink>);

impl Global for WaitingLink {}

/// Shows the public note of someone else, which can be from outside of every vault. It opens nothing
/// but links to the web, and shows no pictures but its own.
pub struct SharedNoteView {
    workspace: WeakEntity<Workspace>,
    typed: Entity<TextField>,
    /// The link that opened the app. Its server is asked only when the person goes on.
    link: Option<SharedPageLink>,
    problem: Option<SharedString>,
    running: Option<Task<()>>,
    opened: Option<Opened>,
    focus: FocusHandle,
    _typed: Subscription,
}

struct Opened {
    note: Arc<SharedNote>,
    text: Entity<ReadingText>,
    _formulas: Entity<Formulas>,
    /// Holds the pictures while they show.
    _pictures: Arc<TempDir>,
}

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    AppLinkKinds::add(AppLinkKind::new("s", open_app_link), cx)?;
    cx.observe_new::<Workspace>(|_, window, cx| {
        let Some(window) = window else { return };
        if let Some(link) = cx.default_global::<WaitingLink>().0.take() {
            cx.defer_in(window, |workspace, window, cx| {
                SharedNoteView::open(Some(link), workspace, window, cx);
            });
        }
    })
    .detach();
    Ok(())
}

/// Reads `pitaya://s/{id}?server={address}#k={key}`.
fn link_of(link: &AppLink, cx: &App) -> Option<SharedPageLink> {
    let server = match link.parameter("server") {
        Some(server) => server.parse().ok()?,
        None => cx.global::<SyncServices>().official.clone()?,
    };
    SharedPageLink::new(server, link.path(), link.fragment()).ok()
}

fn open_app_link(link: &AppLink, cx: &mut App) -> bool {
    let Some(link) = (link.kind() == "s").then(|| link_of(link, cx)).flatten() else {
        return false;
    };
    let active = cx.active_window().and_then(|window| window.downcast());
    let others = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast());
    let shells: Vec<gpui::WindowHandle<Shell>> = active.into_iter().chain(others).collect();
    for shell in &shells {
        let link = link.clone();
        let is_open = shell.update(cx, |shell, window, cx| {
            let workspace = shell.workspace()?.clone();
            workspace.update(cx, |workspace, cx| {
                SharedNoteView::open(Some(link), workspace, window, cx);
            });
            window.activate_window();
            Some(())
        });
        if let Ok(Some(())) = is_open {
            return true;
        }
    }
    cx.set_global(WaitingLink(Some(link)));
    let alert = Alert {
        title: tr!("Open a vault to read the public note").into(),
        message: tr!("The note shows as soon as a vault is open.").into(),
        buttons: vec![AlertButton {
            label: "OK".into(),
            role: ButtonRole::Default,
        }],
    };
    if let Some(shell) = shells.first() {
        shell
            .update(cx, |_, window, cx| {
                let answer = show_alert(&alert, window, cx);
                cx.background_spawn(async move {
                    answer.await;
                })
                .detach();
            })
            .ok();
    }
    true
}

fn problem(error: &Error) -> SharedString {
    match error {
        Error::NotFound => tr!("This note is no longer on the web").into(),
        Error::Crypto(_) => tr!("The key in this link does not open the note").into(),
        error => sentence(error),
    }
}

/// Reads a page and puts its pictures where they can be drawn from.
fn read(page: &[u8]) -> Result<(SharedNote, TempDir)> {
    let note = SharedNote::parse(page)?;
    let folder = tempfile::tempdir()?;
    for (index, picture) in note.pictures.iter().enumerate() {
        fs::write(picture_file(folder.path(), index, &note), &picture.bytes)?;
    }
    Ok((note, folder))
}

fn picture_file(folder: &Path, index: usize, note: &SharedNote) -> std::path::PathBuf {
    folder.join(format!("{index}.{}", note.pictures[index].extension))
}

impl SharedNoteView {
    pub fn open(
        link: Option<SharedPageLink>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let handle = cx.weak_entity();
        let view = cx.new(|cx| Self::new(link, handle, window, cx));
        workspace.open_modal(ModalKind::Dialog, LABEL, view, window, cx);
    }

    fn new(
        link: Option<SharedPageLink>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let typed =
            cx.new(|cx| TextField::new(tr!("Link"), window, cx).placeholder("https://…/s/…#k=…"));
        Self {
            _typed: cx.subscribe_in(&typed, window, |this, _, event, window, cx| {
                if matches!(event, TextFieldEvent::Submitted) {
                    this.go_on(window, cx);
                }
            }),
            focus: cx.focus_handle(),
            workspace,
            typed,
            link,
            problem: None,
            running: None,
            opened: None,
        }
    }

    fn asked_link(&self, cx: &App) -> Result<SharedPageLink, SharedString> {
        if let Some(link) = &self.link {
            return Ok(link.clone());
        }
        let text = self.typed.read(cx).text(cx);
        if AppLink::is_one(&text) {
            let link = AppLink::parse(text.trim()).filter(|link| link.kind() == "s");
            let link = link.and_then(|link| link_of(&link, cx));
            return link.ok_or_else(|| tr!("This is not the link of a public note").into());
        }
        text.parse()
            .map_err(|error: sync_client::InvalidPageLink| sentence(&error))
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let link = match self.asked_link(cx) {
            Ok(link) => link,
            Err(problem) => {
                self.problem = Some(problem);
                return cx.notify();
            }
        };
        self.problem = None;
        let page = SyncAccount::on(&link.server, cx)
            .read(cx)
            .shared_page(link, cx);
        let read = cx.background_spawn(async move {
            let page = page.await.map_err(|error| problem(&error))?;
            read(&page).map_err(|error| {
                log::warn!("a public note cannot be read: {error:#}");
                SharedString::from(tr!("This version of the app cannot read the note"))
            })
        });
        self.running = Some(cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| {
                this.running = None;
                match read {
                    Ok((note, pictures)) => this.show(note, pictures, window, cx),
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show(
        &mut self,
        note: SharedNote,
        pictures: TempDir,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (note, pictures) = (Arc::new(note), Arc::new(pictures));
        let find = {
            let (note, pictures) = (note.clone(), pictures.clone());
            move |destination: &str| {
                let index = note.picture_at(destination)?;
                let file = picture_file(pictures.path(), index, &note);
                Some(Resource::Path(file.into()))
            }
        };
        let text = SharedString::from(note.markdown.clone());
        let text = cx.new(|cx| ReadingText::with_pictures(text, find, window, cx));
        let preview = text.read(cx).preview().clone();
        let editor = preview.read(cx).editor().clone();
        let layer = editor.update(cx, |editor, _| editor.add_decoration_layer(FORMULA_LAYER));
        self.opened = Some(Opened {
            note,
            text,
            _formulas: Formulas::draw_in(preview, layer, cx),
            _pictures: pictures,
        });
        window.focus(&self.focus, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = self.opened.as_ref().filter(|_| self.running.is_none()) else {
            return;
        };
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let note = opened.note.clone();
        let vault = workspace.read(cx).vault().read(cx);
        let settings = vault.settings(cx).editor.clone();
        let vault = vault.vault().clone();
        self.problem = None;
        let saved = cx.background_spawn(async move { note.save(&vault, &settings) });
        self.running = Some(cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.running = None;
                match saved {
                    Ok(path) => {
                        cx.emit(DismissEvent);
                        workspace.update(cx, |_, cx| {
                            cx.defer_in(window, |workspace, window, cx| {
                                workspace.open_path(path, None, window, cx);
                            });
                        });
                    }
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn render_question(&self) -> AnyElement {
        let row = match &self.link {
            Some(link) => SettingsRow::new("public-note.server", tr!("Server"))
                .child(Label::new(link.server.to_string()).tone(Tone::Secondary)),
            None => {
                let field = div()
                    .debug_selector(|| "public-note.link".into())
                    .w(rems_from_px(420.))
                    .child(self.typed.clone());
                SettingsRow::new("public-note.link", tr!("Link")).child(field)
            }
        };
        SettingsSection::untitled()
            .child(row.problem(self.problem.clone()))
            .footer(tr!(
                "The app asks the server in the link for the note, without your account. The \
                     key in the link stays on this computer."
            ))
            .into_any_element()
    }

    fn render_note(&self, opened: &Opened, cx: &Context<Self>) -> AnyElement {
        let text = div()
            .id("public-note.text")
            .debug_selector(|| "public-note.text".into())
            .h(rems_from_px(HEIGHT))
            .px(rems_from_px(16.))
            .py(rems_from_px(12.))
            .rounded(rems_from_px(8.))
            .border_1()
            .bg(cx.theme().colors.background)
            .border_color(cx.theme().colors.border)
            .overflow_y_scroll()
            .child(opened.text.clone());
        let left_out = (opened.note.left_out > 0).then(|| {
            Label::new(tr!(
                "Some pictures are left out, because they are too large or are SVG drawings."
            ))
            .tone(Tone::Secondary)
        });
        let problem = self.problem.clone();
        let problem = problem.map(|problem| Label::new(problem).tone(Tone::Error));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(text)
            .children(left_out)
            .children(problem)
            .into_any_element()
    }
}

impl EventEmitter<DismissEvent> for SharedNoteView {}

impl Focusable for SharedNoteView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.link.is_some() || self.opened.is_some() {
            true => self.focus.clone(),
            false => self.typed.focus_handle(cx),
        }
    }
}

impl Render for SharedNoteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_busy = self.running.is_some();
        let (title, by, content) = match &self.opened {
            None => (LABEL.into(), None, self.render_question()),
            Some(opened) => {
                let by = opened.note.author.as_ref();
                let by = by.filter(|author| !author.is_empty());
                (
                    SharedString::from(opened.note.title.clone()),
                    by.map(|author| tr!("Shared by {author}")),
                    self.render_note(opened, cx),
                )
            }
        };
        let done = cx.listener(|_, (): &(), _, cx| cx.emit(DismissEvent));
        let done = move |window: &mut Window, cx: &mut App| done(&(), window, cx);
        let go_on = cx.listener(|this, (): &(), window, cx| match this.opened.is_some() {
            true => this.save(window, cx),
            false => this.go_on(window, cx),
        });
        let go_on = move |window: &mut Window, cx: &mut App| go_on(&(), window, cx);
        let (close, action) = match self.opened.is_some() {
            true => (tr!("Close"), tr!("Save a Copy")),
            false => (tr!("Cancel"), tr!("Open")),
        };
        let asks = self.opened.is_none();
        let submit = cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let is_enter = event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
            if asks && is_enter && this.focus.is_focused(window) {
                cx.stop_propagation();
                this.go_on(window, cx);
            }
        });
        let spinner = is_busy.then(|| Spinner::new("public-note.busy", tr!("Waiting")));
        div()
            .id("public-note")
            .track_focus(&self.focus)
            .on_key_down(submit)
            .debug_selector(|| "public-note".into())
            .child(
                dialog::body(WIDTH)
                    .child(match by {
                        Some(by) => dialog::header(title, cx).detail(by),
                        None => dialog::header(title, cx),
                    })
                    .child(content)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(rems_from_px(8.))
                            .children(spinner)
                            .child(dialog::quiet_button(
                                "public-note.close",
                                close,
                                false,
                                done,
                            ))
                            .child(button("public-note.go-on", action, true, is_busy, go_on)),
                    ),
            )
    }
}
