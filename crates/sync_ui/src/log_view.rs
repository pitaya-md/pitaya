use std::{collections::HashSet, time::SystemTime};

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, WeakEntity, Window, div,
};
use history_ui::{day_name, local};
use jiff::Zoned;
use language::{Text, tr};
use row_list::{FilterChanged, FilteredList, RowList, RowListEvent};
use settings_ui::DialogHeader;
use sync_engine::{Activity, ActivityKind};
use ui::{ModalKind, SegmentedControl, ThemeContext, rems_from_px};
use vault::VaultPath;
use workspace::Workspace;

use crate::{
    ConflictView, VaultSync,
    activity_row::{ActivityRow, Weight, weight},
    form::button,
};

const WIDTH: f32 = 820.;
const HEIGHT: f32 = 600.;
/// Keeps the list out of the round corner of the dialog.
const CORNER: f32 = 16.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Only(Weight),
}

const FILTERS: [(Text, Filter); 4] = [
    (tr!("All"), Filter::All),
    (tr!("Information"), Filter::Only(Weight::Information)),
    (tr!("Warnings"), Filter::Only(Weight::Warning)),
    (tr!("Errors"), Filter::Only(Weight::Error)),
];

/// Everything that sync did in a vault and what stopped it, also while sync is off.
pub struct LogView {
    sync: WeakEntity<VaultSync>,
    workspace: WeakEntity<Workspace>,
    /// The newest first.
    activities: Vec<Activity>,
    filtered: Entity<FilteredList<ActivityRow>>,
    filter: Filter,
    reading: Reading,
    problem: Option<SharedString>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Done,
    Running,
    /// More happened since the reading began.
    RunningAndOutdated,
}

fn clock_time(at: SystemTime) -> String {
    local(at).strftime("%H:%M:%S").to_string()
}

fn is_shown(filter: Filter, activity: &Activity) -> bool {
    match filter {
        Filter::All => true,
        Filter::Only(wanted) => weight(activity.kind) == wanted,
    }
}

fn as_text(activity: &Activity) -> String {
    let at = local(activity.at).strftime("%Y-%m-%d %H:%M:%S");
    format!("{at} {activity}\n")
}

impl LogView {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let sync = VaultSync::of(workspace.vault(), cx);
        let this = cx.weak_entity();
        let view = cx.new(|cx| Self::new(&sync, this, window, cx));
        let list = view.read(cx).list(cx);
        workspace.open_modal(ModalKind::Dialog, tr!("Sync log"), view, window, cx);
        window.focus(&list.focus_handle(cx), cx);
    }

    fn new(
        sync: &Entity<VaultSync>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|cx| RowList::new(tr!("Sync log"), cx).with_details());
        let this = cx.weak_entity();
        let filtered = cx.new(|cx| {
            FilteredList::new(tr!("Find in the Log"), list.clone(), window, cx)
                .beside_field(move |cx| Self::filter_control(&this, cx))
        });
        let mut this = Self {
            _subscriptions: [
                cx.observe(sync, |this, _, cx| this.read(cx)),
                cx.subscribe(&filtered, |this, _, _: &FilterChanged, cx| {
                    this.show_rows(cx);
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| match event {
                    RowListEvent::Opened(ActivityRow::Done { key, .. }) => {
                        this.open_file(*key, window, cx);
                    }
                    RowListEvent::Toggled(ActivityRow::Done { key, .. }) => {
                        this.resolve(*key, window, cx);
                    }
                    RowListEvent::Left => cx.emit(DismissEvent),
                    _ => {}
                }),
            ],
            sync: sync.downgrade(),
            workspace,
            activities: Vec::new(),
            filtered,
            filter: Filter::All,
            reading: Reading::Done,
            problem: None,
            focus: cx.focus_handle(),
        };
        this.read(cx);
        this
    }

    fn list(&self, cx: &App) -> Entity<RowList<ActivityRow>> {
        self.filtered.read(cx).list().clone()
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if self.reading != Reading::Done {
            self.reading = Reading::RunningAndOutdated;
            return;
        }
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        self.reading = Reading::Running;
        let log = sync.read(cx).read_log(cx);
        cx.spawn(async move |this, cx| {
            let log = log.await;
            this.update(cx, |this, cx| {
                match log {
                    Ok(activities) => {
                        this.activities = activities;
                        this.problem = None;
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                let is_outdated = this.reading == Reading::RunningAndOutdated;
                this.reading = Reading::Done;
                this.show_rows(cx);
                if is_outdated {
                    this.read(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// What the filters leave, with its place in the log.
    fn matching(&self, cx: &App) -> impl Iterator<Item = (usize, &Activity)> {
        let query = self.filtered.read(cx).query(cx);
        let filter = self.filter;
        let all = self.activities.iter().rev().enumerate();
        let matching = all.filter(move |(_, activity)| {
            is_shown(filter, activity) && activity.to_string().to_lowercase().contains(&query)
        });
        matching.collect::<Vec<_>>().into_iter().rev()
    }

    fn show_rows(&self, cx: &mut Context<Self>) {
        let today = Zoned::now().date();
        let sync = self.sync.upgrade();
        let conflicts = sync.iter().flat_map(|sync| sync.read(cx).conflicts());
        // Only the newest line about a note offers to resolve it.
        let mut still_waiting: HashSet<&str> = conflicts.map(VaultPath::as_str).collect();
        let mut last_day = None;
        let mut rows = Vec::new();
        for (key, activity) in self.matching(cx) {
            let day = local(activity.at).date();
            if last_day.replace(day) != Some(day) {
                rows.push(ActivityRow::Day(day_name(day, today).into()));
            }
            let waits = activity.kind == ActivityKind::Conflicted
                && still_waiting.remove(activity.path.as_str());
            let time = clock_time(activity.at);
            rows.push(ActivityRow::new(key, activity, time, waits));
        }
        let empty_text = match (&self.problem, self.activities.is_empty()) {
            (Some(problem), _) => problem.clone(),
            (None, true) => tr!("Nothing was synced yet").into(),
            (None, false) => tr!("Nothing in the log matches").into(),
        };
        self.list(cx).update(cx, |list, cx| {
            list.set_rows(rows, empty_text, cx);
        });
        cx.notify();
    }

    /// Opens the file that a line is about, if it is still there.
    fn open_file(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let activity = self.activities.iter().rev().nth(key);
        let Some(path) = activity.and_then(|activity| VaultPath::parse(&activity.path).ok()) else {
            return;
        };
        let opened = self.workspace.update(cx, |workspace, cx| {
            let snapshot = workspace.vault().read(cx).vault().snapshot();
            let is_file = snapshot
                .entry(&path)
                .is_some_and(|entry| entry.stamp().is_some());
            if is_file {
                workspace.open_path(path, None, window, cx);
            }
            is_file
        });
        if opened.unwrap_or_default() {
            cx.emit(DismissEvent);
        }
    }

    /// Shows both versions of the note in the place of the log.
    fn resolve(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let activity = self.activities.iter().rev().nth(key);
        let Some(path) = activity.and_then(|activity| VaultPath::parse(&activity.path).ok()) else {
            return;
        };
        cx.emit(DismissEvent);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    ConflictView::open(Some(&path), workspace, window, cx);
                })
                .ok();
        });
    }

    fn filter_control(this: &WeakEntity<Self>, cx: &App) -> AnyElement {
        let current = this
            .upgrade()
            .map_or(Filter::All, |this| this.read(cx).filter);
        let selected = FILTERS.iter().position(|(_, filter)| *filter == current);
        let this = this.clone();
        SegmentedControl::new(
            "log.filter",
            tr!("What to show"),
            FILTERS.map(|(name, _)| name),
            selected.unwrap_or_default(),
        )
        .on_select(move |index, _, cx| {
            this.update(cx, |this, cx| {
                this.filter = FILTERS[index].1;
                this.show_rows(cx);
            })
            .ok();
        })
        .into_any_element()
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = self.matching(cx).map(|(_, activity)| as_text(activity));
        let text = text.collect::<String>();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

impl EventEmitter<DismissEvent> for LogView {}

impl Focusable for LogView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let close = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
            }
        };
        let copy = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.copy(cx)).ok();
        };
        let is_empty = self.matching(cx).next().is_none();
        div()
            .track_focus(&self.focus)
            .debug_selector(|| "sync-log".into())
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .h(rems_from_px(HEIGHT))
            .pb(rems_from_px(CORNER))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(rems_from_px(20.))
                    .py(rems_from_px(12.))
                    .border_b_1()
                    .border_color(cx.theme().colors.border)
                    .child(DialogHeader::new(tr!("Sync Log"), close).child(button(
                        "log.copy",
                        tr!("Copy"),
                        false,
                        is_empty,
                        copy,
                    ))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(rems_from_px(20.))
                    .pt(rems_from_px(16.))
                    .child(self.filtered.clone()),
            )
    }
}
