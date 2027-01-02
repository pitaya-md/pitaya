use gpui::{App, AppContext, Entity};
use language::tr;
use live_index::{Answered, LiveIndex};
use notes_index::Snapshot;
use workspace::{OpenVault, PanelBadge};

use crate::todays_tasks::TodaysTasks;

const MOST_COUNTED: usize = 99;

/// How many tasks are due today and before.
pub(crate) fn due_badge(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<PanelBadge> {
    let index = LiveIndex::of(vault, cx);
    let tasks = cx.new(|cx| TodaysTasks::new(&index, Snapshot::due_tasks, cx));
    let badge = cx.new(|cx| {
        cx.observe(&tasks, |_, tasks, cx| {
            tasks.update(cx, |tasks, cx| tasks.refresh(cx));
        })
        .detach();
        cx.subscribe(&tasks, |badge: &mut PanelBadge, tasks, _: &Answered, cx| {
            badge.0 = match tasks.read(cx).latest(cx).copied().unwrap_or_default() {
                0 => None,
                count @ ..=MOST_COUNTED => Some(tr!("{count} due").into()),
                _ => Some(tr!("{count}+ due", count = MOST_COUNTED).into()),
            };
            cx.notify();
        })
        .detach();
        PanelBadge::default()
    });
    tasks.update(cx, |tasks, cx| tasks.refresh(cx));
    cx.observe_release(&badge, move |_, _| drop(tasks)).detach();
    badge
}
