use futures::future::{join, join_all};
use gpui::{Action, App, AsyncWindowContext, Context, Entity, EntityId, Task, Window};
use language::tr;
use rustc_hash::FxHashSet;
use ui::{Alert, AlertButton, ButtonRole, KeepTyped, show_alert};

use super::{MOST_CLOSED_TABS, Workspace};
use crate::{
    actions::{CloseTab, CloseWindow},
    document::Flushed,
    item::{ItemHandle, Location},
    note_view::title,
    pane::{Tab, TabId},
    pane_tree::PaneId,
};

/// What a window does when a tab, the window or the app closes with text that is not in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leave {
    KeepOpen,
    Close,
}

impl Workspace {
    /// Closes a tab once its text is on disk. When it cannot be saved, the user decides.
    pub fn close_tab(
        &mut self,
        pane: PaneId,
        tab: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = (pane.clone(), tab.clone());
        self.leave_tab(pane, tab, window, cx, move |this, window, cx| {
            this.remove_tab(&closed.0, &closed.1, window, cx);
        });
    }

    /// Goes on once the text of a tab is on disk. When it cannot be saved, the user decides.
    pub(super) fn leave_tab(
        &mut self,
        pane: PaneId,
        tab: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
        next: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let found = self.panes.get(&pane).map(|(pane, _)| pane.read(cx));
        let Some(found) = found.and_then(|pane| pane.tab(&tab)) else {
            return;
        };
        let title = found.title(cx).to_string();
        let item = found.item().filter(|item| {
            let is_shown = |source| self.is_shown_elsewhere(&tab, source, cx);
            item.is_unsaved(cx) && !item.source(cx).is_some_and(is_shown)
        });
        let Some(item) = item.map(ItemHandle::boxed_clone) else {
            return next(self, window, cx);
        };
        if !self.closing.insert(tab.clone()) {
            return;
        }
        let flushed = item.flush(cx);
        cx.spawn_in(window, async move |this, cx| {
            let leave = match flushed.await {
                Flushed::Saved => Leave::Close,
                flushed => ask_to_leave(&[(title, flushed)], cx).await,
            };
            this.update_in(cx, |this, window, cx| {
                this.closing.remove(&tab);
                if leave == Leave::Close {
                    item.abandon(cx);
                    next(this, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Closes the open tab, which does nothing to a pinned one, or the window when there is none.
    pub(super) fn close_active_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane().read(cx);
        match pane.active_tab() {
            Some(tab) if tab.is_pinned() => {}
            Some(tab) => {
                let (pane, tab) = (self.active_pane.clone(), tab.id().clone());
                self.close_tab(pane, tab, window, cx);
            }
            None => window.dispatch_action(Box::new(CloseWindow), cx),
        }
    }

    /// Closes the tabs of the active pane that are neither open nor pinned, from the place `from`.
    pub(super) fn close_other_tabs(
        &mut self,
        from: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane().read(cx);
        let active = pane.active_tab_id();
        let others = pane.tabs().skip(from);
        let others = others.filter(|tab| !tab.is_pinned() && Some(tab.id()) != active);
        let others: Vec<_> = others.map(|tab| tab.id().clone()).collect();
        for tab in others {
            self.close_tab(self.active_pane.clone(), tab, window, cx);
        }
    }

    /// Closes the tab of an item in every pane that has one, such as when its plugin closes it.
    pub fn close_item(&mut self, location: &Location, window: &mut Window, cx: &mut Context<Self>) {
        let panes = self.panes.values().map(|(pane, _)| pane.read(cx));
        let tabs = panes.filter_map(|pane| Some((pane.id().clone(), pane.tab_of(location)?)));
        for (pane, tab) in tabs.collect::<Vec<_>>() {
            self.close_tab(pane, tab, window, cx);
        }
    }

    fn is_shown_elsewhere(&self, tab: &TabId, source: EntityId, cx: &App) -> bool {
        self.panes.values().any(|(pane, _)| {
            let mut others = pane.read(cx).tabs().filter(|other| other.id() != tab);
            others.any(|other| {
                let shown = other.item().and_then(|item| item.source(cx));
                shown == Some(source)
            })
        })
    }

    fn remove_tab(
        &mut self,
        pane: &PaneId,
        tab: &TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, _)) = self.panes.get(pane) else {
            return;
        };
        let removed = pane
            .clone()
            .update(cx, |pane, cx| pane.remove(tab, window, cx));
        if let Some(tab) = removed {
            let location = tab.location(cx);
            self.history.leave(&location);
            self.closed_tabs.push(location);
            if self.closed_tabs.len() > MOST_CLOSED_TABS {
                self.closed_tabs.remove(0);
            }
        }
        self.drop_empty_panes(window, cx);
    }

    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(location) = self.closed_tabs.pop() {
            let files = self.vault.read(cx).files();
            if location
                .path
                .as_ref()
                .is_none_or(|path| files.contains(path))
            {
                self.open(location, window, cx);
                return;
            }
        }
    }

    /// Items that edit something else than the notes of the vault, each source once.
    fn unsaved_items(&self, cx: &App) -> Vec<Box<dyn ItemHandle>> {
        let documents = self.vault.read(cx).all_unsaved();
        let mut seen: FxHashSet<_> = documents.map(Entity::entity_id).collect();
        let panes = self.panes.values().map(|(pane, _)| pane.read(cx));
        let items = panes.flat_map(|pane| pane.tabs().filter_map(Tab::item));
        let unsaved = items.filter(|item| {
            item.is_unsaved(cx) && item.source(cx).is_none_or(|source| seen.insert(source))
        });
        unsaved.map(ItemHandle::boxed_clone).collect()
    }

    /// Saves all notes and the session, and tells whether the window may close. When a note cannot
    /// be saved, the user decides.
    pub fn prepare_to_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        self.leave_vault(false, window, cx)
    }

    /// The same. When the vault `comes_back` at once, that puts drafts into their notes, so the user
    /// has nothing to decide about them.
    pub(crate) fn leave_vault(
        &mut self,
        comes_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        // It reaches the field with the focus before the task below starts.
        window.dispatch_action(KeepTyped.boxed_clone(), cx);
        self.vault
            .update(cx, |vault, _| vault.forget_ended_changes());
        cx.spawn_in(window, async move |this, cx| {
            let changes = this.update(cx, |this, cx| this.vault.read(cx).finish_changes(cx));
            let failed = match changes {
                Ok(changes) => changes.await,
                Err(_) => return true,
            };
            let flushing = this.update(cx, |this, cx| {
                let items = this.unsaved_items(cx);
                let saving = join_all(items.iter().map(|item| item.flush(cx)));
                let unsaved = this.vault.update(cx, |vault, cx| vault.flush_all(cx));
                (items, join(unsaved, saving))
            });
            let Ok((items, flushing)) = flushing else {
                return true;
            };
            let (unsaved, saved) = flushing.await;
            let items: Vec<_> = items
                .into_iter()
                .zip(saved)
                .filter(|(_, flushed)| *flushed != Flushed::Saved)
                .collect();
            let names = cx.update(|_, cx| {
                let notes = unsaved.iter().map(|(document, flushed)| {
                    let path = document.read(cx).path();
                    (title(path).to_owned(), *flushed)
                });
                let others = items.iter();
                let others = others.map(|(item, flushed)| (item.title(cx).to_string(), *flushed));
                notes.chain(others).collect::<Vec<_>>()
            });
            let mut names = names.unwrap_or_default();
            for name in failed {
                if names.iter().all(|(unsaved, _)| *unsaved != name) {
                    names.push((name, Flushed::Unsaved));
                }
            }
            let is_kept = names.iter().all(|(_, flushed)| is_kept(*flushed));
            let needs_answer = !names.is_empty() && !(is_kept && comes_back);
            if needs_answer && ask_to_leave(&names, cx).await == Leave::KeepOpen {
                return false;
            }
            let written = this.update(cx, |this, cx| this.write_session(cx));
            if let Ok(written) = written {
                written.await;
            }
            this.update(cx, |this, cx| {
                this.vault.update(cx, |vault, _| {
                    for (document, _) in &unsaved {
                        vault.leave_to_draft(document);
                    }
                });
                for (item, _) in &items {
                    item.abandon(cx);
                }
            })
            .ok();
            true
        })
    }
}

fn is_kept(flushed: Flushed) -> bool {
    matches!(flushed, Flushed::Drafted | Flushed::Held)
}

async fn ask_to_leave(names: &[(String, Flushed)], cx: &mut AsyncWindowContext) -> Leave {
    let is_kept = names.iter().all(|(_, flushed)| is_kept(*flushed));
    let is_held = names.iter().any(|(_, flushed)| *flushed == Flushed::Held);
    let what = match names {
        [(name, _)] => tr!("“{name}” could not be saved"),
        names => {
            let count = names.len();
            tr!(count, one: "{count} tab could not be saved", other: "{count} tabs could not be saved")
        }
    };
    let (message, close, role) = if is_kept && is_held {
        (
            tr!(
                "Its folder may be gone, or another program changed the file. Pitaya keeps the \
                 text and puts it back when you open it again."
            ),
            tr!("Close and Keep Text"),
            ButtonRole::Normal,
        )
    } else if is_kept {
        (
            tr!("The text is kept as a draft, which you find with “Show Recovered Texts”."),
            tr!("Close and Keep Draft"),
            ButtonRole::Normal,
        )
    } else {
        (
            tr!("The text could not be kept as a draft either. Closing now loses it."),
            tr!("Close and Lose Text"),
            ButtonRole::Destructive,
        )
    };
    let alert = Alert {
        title: what.into(),
        message: message.into(),
        buttons: vec![
            AlertButton {
                label: close.into(),
                role,
            },
            AlertButton {
                label: tr!("Keep Open").into(),
                role: ButtonRole::Cancel,
            },
        ],
    };
    let answer = cx.update(|window, cx| show_alert(&alert, window, cx));
    let answer = match answer {
        Ok(answer) => answer.await,
        Err(_) => None,
    };
    if answer == Some(0) {
        Leave::Close
    } else {
        Leave::KeepOpen
    }
}
