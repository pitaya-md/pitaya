//! What a vault takes on the server, and the cleanup of what nobody reads any more.

use std::cmp::Reverse;

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Task, WeakEntity,
    Window, div,
};
use language::tr;
use rustc_hash::FxHashMap;
use settings_ui::{SettingsRow, SettingsSection, open_dialog};
use sync::{
    SyncPath,
    wire::{HistoryUsage, Usage},
};
use sync_client::{Client, Error};
use sync_engine::{ServerHistory, link::Server};
use ui::{IconName, Label, Spinner, Tone, rems_from_px};

use crate::{
    SyncServices, VaultSync,
    account_page::meter,
    dialog::{self, press, quiet_button},
    form::{button, confirm, space},
    sentence,
};

const LARGEST: usize = 4;
const CONFIG: &str = ".pitaya";

/// A folder or a file at the top of the vault, with all that is in it.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    name: String,
    is_folder: bool,
    files: usize,
    bytes: u64,
}

struct Known {
    /// The plan of the account and what all its vaults take. Nothing on a server without plans.
    account: Option<Usage>,
    parts: Vec<Part>,
    /// Nothing on a server that cannot clean up.
    history: Option<HistoryUsage>,
}

impl Known {
    fn read(client: &Client, history: &ServerHistory) -> Result<Self, Error> {
        Ok(Self {
            account: client.usage()?,
            parts: largest(history.sizes()?),
            history: history.usage()?,
        })
    }
}

fn largest(files: Vec<(SyncPath, u64)>) -> Vec<Part> {
    let mut parts: FxHashMap<String, Part> = FxHashMap::default();
    for (path, bytes) in files {
        let (name, is_folder) = match path.as_str().split_once('/') {
            Some((folder, _)) => (folder, true),
            None => (path.as_str(), false),
        };
        let part = parts.entry(name.to_owned()).or_insert_with(|| Part {
            name: name.to_owned(),
            is_folder,
            files: 0,
            bytes: 0,
        });
        part.files += 1;
        part.bytes += bytes;
    }
    let mut parts: Vec<_> = parts.into_values().collect();
    parts.sort_by(|left, right| {
        (Reverse(left.bytes), &left.name).cmp(&(Reverse(right.bytes), &right.name))
    });
    parts.truncate(LARGEST);
    parts
}

impl Part {
    fn row(&self) -> SettingsRow {
        let id = format!("sync.part-{}", self.name);
        let label = match self.name.strip_suffix(".md") {
            _ if self.name == CONFIG => tr!("Settings and Comments").as_str(),
            Some(note) if !self.is_folder => note,
            _ => &self.name,
        };
        let icon = match self.is_folder {
            true => IconName::Folder,
            false => IconName::File,
        };
        let row = SettingsRow::new(id, label.to_owned())
            .icon(icon)
            .child(Label::new(space(self.bytes)).tone(Tone::Secondary));
        match self.files {
            1 => row,
            files => row.description(tr!("{files} files")),
        }
    }
}

/// Only for the owner of a vault, because it is their space and nobody else may clean up.
pub(crate) struct SpaceView {
    sync: WeakEntity<VaultSync>,
    known: Option<Known>,
    is_cleaning: bool,
    freed: Option<u64>,
    problem: Option<SharedString>,
    task: Task<()>,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for SpaceView {}

impl Focusable for SpaceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SpaceView {
    pub fn open(sync: &Entity<VaultSync>, window: &mut Window, cx: &mut App) {
        let sync = sync.downgrade();
        let dialog = cx.new(|cx| {
            let mut this = Self {
                sync,
                known: None,
                is_cleaning: false,
                freed: None,
                problem: None,
                task: Task::ready(()),
                focus: cx.focus_handle(),
            };
            this.read(cx);
            this
        });
        open_dialog(tr!("What Takes Up Space"), dialog, window, cx);
    }

    fn server(&self, cx: &App) -> Option<(Client, ServerHistory)> {
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        let client = sync.account()?.read(cx).client().clone();
        Some((client, sync.server_history()?))
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
        let Some((client, history)) = self.server(cx) else {
            self.problem = Some(tr!("Sync is off").into());
            return;
        };
        let known = cx.background_spawn(async move { Known::read(&client, &history) });
        self.task = cx.spawn(async move |this, cx| {
            let known = known.await;
            this.update(cx, |this, cx| {
                match known {
                    Ok(known) => this.known = Some(known),
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn ask_to_clean_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let history = self.known.as_ref().and_then(|known| known.history.clone());
        let Some(usage) = history else {
            return;
        };
        let answer = confirm(
            tr!("Remove Earlier Versions and Deleted Notes?"),
            tr!(
                "This frees {space} on the server and cannot be undone. Your notes stay as they \
                 are, but nobody can go back to their earlier versions there or restore the \
                 deleted ones.\n\nOpen Pitaya on your other devices first. A note that was \
                 changed there without a connection, and here too, can otherwise need a decision.",
                space = space(usage.bytes)
            ),
            tr!("Remove"),
            window,
            cx,
        );
        self.task = cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| this.clean_up(usage, cx)).ok();
            }
        });
    }

    fn clean_up(&mut self, usage: HistoryUsage, cx: &mut Context<Self>) {
        let Some((_, history)) = self.server(cx) else {
            return;
        };
        self.is_cleaning = true;
        self.freed = None;
        self.problem = None;
        cx.notify();
        let cleaned = cx.background_spawn(async move { history.clean_up(&usage) });
        let sync = self.sync.clone();
        // It goes on when the dialog closes.
        cx.spawn(async move |this, cx| {
            let cleaned = cleaned.await;
            // What waits for space can go up now.
            sync.update(cx, VaultSync::sync_now).ok();
            this.update(cx, |this, cx| {
                this.is_cleaning = false;
                match cleaned {
                    Ok(freed) => {
                        this.freed = Some(freed);
                        this.read(cx);
                    }
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn history_row(&self, usage: &HistoryUsage, cx: &Context<Self>) -> SettingsRow {
        let has_some = usage.old_versions.count + usage.deleted_files.count > 0;
        let clean = press(cx, Self::ask_to_clean_up);
        let label = match self.is_cleaning {
            true => tr!("Removing"),
            false => tr!("Remove…"),
        };
        SettingsRow::new("sync.old-versions", space(usage.bytes))
            .icon(IconName::History)
            .description(tr!("Only these can go without a change to your notes"))
            .children(
                has_some.then(|| button("sync.clean-up", label, false, self.is_cleaning, clean)),
            )
    }

    fn content(&self, known: &Known, cx: &Context<Self>) -> Div {
        let content = div().flex().flex_col().gap(rems_from_px(16.));
        let account = known.account.map(|usage| {
            meter(
                "sync.account-space",
                tr!("All Your Vaults"),
                usage.bytes,
                space,
                cx,
            )
        });
        let parts = known.parts.iter().map(Part::row);
        let parts = SettingsSection::new(tr!("Largest in This Vault")).children(parts);
        let history = known.history.as_ref().map(|usage| {
            SettingsSection::new(tr!("Earlier Versions and Deleted Notes"))
                .child(self.history_row(usage, cx))
        });
        let freed = self.freed.map(|bytes| {
            dialog::note(tr!("{bytes} are free again.", bytes = space(bytes)), cx)
                .debug_selector(|| "sync.freed".to_owned())
        });
        content
            .children(account)
            .children((!known.parts.is_empty()).then_some(parts))
            .children(history)
            .children(freed)
    }

    /// The page with the plans, where the server is the official one.
    fn plans(&self, cx: &App) -> Option<Div> {
        self.known.as_ref()?.account?;
        let sync = self.sync.upgrade()?;
        let link = sync.read(cx).link()?;
        let page = cx.global::<SyncServices>().plans.clone();
        let page = page.filter(|_| link.server == Server::Official)?;
        let open = move |_: &mut Window, cx: &mut App| cx.open_url(&page);
        Some(quiet_button(
            "sync.space-plans",
            tr!("See Plans"),
            false,
            open,
        ))
    }
}

impl Render for SpaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.known {
            Some(known) => Some(self.content(known, cx)),
            None => self.problem.is_none().then(|| {
                let spinner = Spinner::new("sync.space-wait", tr!("Asking the server"));
                div()
                    .flex()
                    .justify_center()
                    .py(rems_from_px(16.))
                    .child(spinner)
            }),
        };
        let retry = self.problem.is_some().then(|| {
            let retry = press(cx, |this: &mut Self, _, cx| this.read(cx));
            quiet_button(
                "sync.space-again",
                tr!("Try Again"),
                self.is_cleaning,
                retry,
            )
        });
        let done = press(cx, |_, _, cx| cx.emit(DismissEvent));
        let done = button("sync.space-done", tr!("Done"), true, false, done);
        dialog::body(dialog::WIDTH)
            .track_focus(&self.focus)
            .debug_selector(|| "sync.space".to_owned())
            .child(dialog::header(tr!("What Takes Up Space"), cx))
            .children(content)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(dialog::footer(
                self.plans(cx),
                retry.into_iter().chain([done]),
            ))
    }
}
