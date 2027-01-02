use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, WeakEntity, Window, div,
};
use language::tr;
use settings_ui::open_settings;
use ui::{Button, IconName, Menu, MenuItem, Popover, Spinner, rems_from_px};
use workspace::{
    ActiveItem, Commands, IdTaken, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace,
    Workspace,
};

use crate::{VaultSync, page::PAGE};

/// The state of sync in the status bar. A vault that is not linked shows nothing.
pub struct SyncStatus {
    sync: WeakEntity<VaultSync>,
    workspace: WeakEntity<Workspace>,
    /// The last problem that a screen reader said.
    problem: Option<SharedString>,
    _follow: Subscription,
}

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    let kind = StatusItemKind::new(SyncStatus::ID, StatusPlace::End, |place, window, cx| {
        let sync = VaultSync::of(&place.vault, cx);
        let window = window.window_handle();
        let workspace = place.workspace.clone();
        sync.update(cx, |sync, _| sync.set_place(window, place.workspace));
        cx.new(|cx| SyncStatus {
            _follow: cx.observe(&sync, |this: &mut SyncStatus, sync, cx| {
                this.say_problem(&sync, cx);
                cx.notify();
            }),
            workspace,
            problem: None,
            sync: sync.downgrade(),
        })
    });
    StatusItemKinds::add(kind, cx)
}

impl SyncStatus {
    pub const ID: &'static str = "sync";

    /// Has a screen reader say that sync stopped, and that it works again. It says nothing of what
    /// comes in between, such as each new try to connect.
    fn say_problem(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let sync = sync.read(cx);
        let Some(summary) = sync.summary().filter(|summary| !summary.is_working) else {
            return;
        };
        let words = match summary.icon {
            Some(IconName::CircleCheck) if self.problem.take().is_some() => summary.text,
            Some(IconName::CircleCheck) => return,
            Some(IconName::Minus) if !sync.is_paused() => return,
            _ if self.problem.as_ref() == Some(&summary.text) => return,
            _ => {
                self.problem = Some(summary.text.clone());
                summary.text
            }
        };
        let words = match says_sync(&words) {
            true => words,
            false => tr!("Sync: {words}").into(),
        };
        self.workspace
            .update(cx, |workspace, cx| workspace.say(words, cx))
            .ok();
    }
}

/// Whether the words make sense without `Sync` before them.
fn says_sync(words: &str) -> bool {
    let words = words.to_lowercase();
    words.contains("sync") || words.contains(&tr!("sync", context: "part of a word").to_lowercase())
}

fn command_item(id: &str, cx: &App) -> Option<MenuItem> {
    let command = Commands::get(id, cx)?;
    Some(Commands::menu_item(command.action(), cx))
}

impl StatusItem for SyncStatus {
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
}

impl Render for SyncStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = div().flex().items_center().gap(rems_from_px(4.));
        let sync = self.sync.upgrade();
        let Some(summary) = sync.and_then(|sync| sync.read(cx).summary()) else {
            return item;
        };
        let button = Button::status_item("sync-status", summary.text.clone());
        let button = match summary.icon {
            Some(icon) => button.icon(icon),
            None => button,
        };
        let sync = self.sync.clone();
        let menu = Popover::menu(button, move |menu, _, cx| {
            let Some(state) = sync.upgrade() else {
                return menu;
            };
            let state = state.read(cx);
            let act = |act: fn(&mut VaultSync, &mut Context<VaultSync>)| {
                let sync = sync.clone();
                move |_: &mut Window, cx: &mut App| {
                    sync.update(cx, act).ok();
                }
            };
            let pause = if state.is_paused() {
                tr!("Resume")
            } else {
                tr!("Pause")
            };
            let menu = state.news().into_iter().fold(menu, Menu::heading);
            let menu = match state.summary().and_then(|summary| summary.remedy()) {
                Some(label) => menu
                    .item(MenuItem::new(label, |_, cx| open_settings(Some(PAGE), cx)))
                    .separator(),
                None => menu,
            };
            let has_conflicts = !state.conflicts().is_empty();
            let menu = match command_item("sync.conflicts", cx).filter(|_| has_conflicts) {
                Some(item) => menu.item(item).separator(),
                None => menu,
            };
            let menu = menu
                .item(
                    MenuItem::new(tr!("Sync Now"), act(VaultSync::sync_now))
                        .disabled(!state.is_on()),
                )
                .item(
                    MenuItem::new(pause, act(VaultSync::toggle_paused))
                        .disabled(!state.is_running()),
                )
                .separator();
            let menu = match command_item("sync.log", cx) {
                Some(item) => menu.item(item),
                None => menu,
            };
            menu.item(MenuItem::new(tr!("Sync Settings…"), |_, cx| {
                open_settings(Some(PAGE), cx);
            }))
        });
        item.debug_selector(|| "sync-status".to_owned())
            .children(
                summary
                    .is_working
                    .then(|| Spinner::new("sync-working", summary.text).size(rems_from_px(12.))),
            )
            .child(menu)
    }
}
