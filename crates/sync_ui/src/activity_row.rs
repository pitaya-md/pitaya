use std::borrow::Cow;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Window,
    div,
};
use language::{Text, tr};
use row_list::{Row, RowListEvent, RowPlace, RowTitle};
use sync_engine::{Activity, ActivityKind};
use ui::{Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, Tone, rems_from_px};

/// A line of the log, or the day of the ones below it.
#[derive(Clone, PartialEq)]
pub(crate) enum ActivityRow {
    Day(SharedString),
    Done {
        /// The place in the log.
        key: usize,
        icon: IconName,
        title: SharedString,
        detail: SharedString,
        time: SharedString,
        /// Whether the note still waits for a decision.
        waits: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Weight {
    Information,
    Warning,
    Error,
}

pub(crate) fn weight(kind: ActivityKind) -> Weight {
    match kind {
        ActivityKind::Waiting | ActivityKind::Interrupted => Weight::Error,
        kind if kind.is_problem() => Weight::Warning,
        _ => Weight::Information,
    }
}

fn icon(kind: ActivityKind) -> IconName {
    match kind {
        ActivityKind::Uploaded => IconName::ArrowUpRight,
        ActivityKind::Downloaded => IconName::Download,
        ActivityKind::Merged => IconName::ArrowDownUp,
        ActivityKind::Resolved | ActivityKind::Finished => IconName::Check,
        ActivityKind::KeptBoth => IconName::Copy,
        ActivityKind::KeptVersion | ActivityKind::Restored | ActivityKind::Replaced => {
            IconName::History
        }
        ActivityKind::TrashedHere
        | ActivityKind::DeletedThere
        | ActivityKind::Erased
        | ActivityKind::Lost => IconName::Trash,
        ActivityKind::Closed | ActivityKind::ClosedTrade => IconName::Lock,
        ActivityKind::RenamedHere | ActivityKind::RenamedThere => IconName::Pencil,
        ActivityKind::Conflicted
        | ActivityKind::LeftOpen
        | ActivityKind::Waiting
        | ActivityKind::Interrupted
        | ActivityKind::ServerWentBack => IconName::TriangleWarning,
    }
}

fn title(kind: ActivityKind) -> Text {
    match kind {
        ActivityKind::Uploaded => tr!("Uploaded"),
        ActivityKind::Downloaded => tr!("Downloaded"),
        ActivityKind::Merged => tr!("Combined the changes of two devices"),
        ActivityKind::Conflicted => tr!("Changed here and on another device"),
        ActivityKind::Resolved => tr!("Conflict resolved"),
        ActivityKind::KeptBoth => tr!("Kept both versions"),
        ActivityKind::KeptVersion => tr!("Kept the text from another device in the history"),
        ActivityKind::TrashedHere => {
            tr!("Moved to the trash, because it was deleted on another device")
        }
        ActivityKind::DeletedThere => tr!("Deleted on the server"),
        ActivityKind::Erased => tr!("Removed the earlier versions on the server"),
        ActivityKind::Closed => tr!("Kept the earlier versions of a deleted file restricted"),
        ActivityKind::LeftOpen => {
            tr!("Not restricted again, because another file has its name now")
        }
        ActivityKind::ClosedTrade => {
            tr!("Restricted, because it traded names with something restricted")
        }
        ActivityKind::RenamedHere => tr!("Renamed like on another device"),
        ActivityKind::RenamedThere => tr!("Renamed on the server"),
        ActivityKind::Restored => {
            tr!("Undid a change to a file you may only read. Your text is among the recovered ones")
        }
        ActivityKind::Replaced => {
            tr!("Took the version from another device. Yours is among the recovered ones")
        }
        ActivityKind::Lost => tr!("Moved to the trash here, because you can no longer open it"),
        ActivityKind::Waiting => tr!("Cannot sync yet"),
        ActivityKind::Interrupted => tr!("Sync was interrupted"),
        ActivityKind::ServerWentBack => {
            tr!(
                "The server went back to an earlier copy, so everything was compared again. \
                 Notes deleted since then can be back"
            )
        }
        ActivityKind::Finished => tr!("Up to date with the server"),
    }
}

impl ActivityRow {
    pub(crate) fn new(key: usize, activity: &Activity, time: String, waits: bool) -> Self {
        let detail = match (activity.path.as_str(), activity.detail.as_str()) {
            (path, "") => Cow::Borrowed(path),
            ("", detail) => Cow::Borrowed(detail),
            (path, detail) => Cow::Owned(format!("{path} ({detail})")),
        };
        Self::Done {
            key,
            icon: icon(activity.kind),
            title: title(activity.kind).into(),
            detail: detail.into_owned().into(),
            time: time.into(),
            waits,
        }
    }
}

impl Row for ActivityRow {
    type Key = usize;

    fn key(&self) -> Option<usize> {
        match self {
            Self::Day(_) => None,
            Self::Done { key, .. } => Some(*key),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        let (key, icon, title, detail, time, waits) = match self {
            Self::Day(day) => return RowTitle::new(day.clone()).into_any_element(),
            Self::Done {
                key,
                icon,
                title,
                detail,
                time,
                waits,
            } => (*key, *icon, title, detail, time, *waits),
        };
        let row = place.list_row(title.clone()).icon(icon);
        let resolve = waits.then(|| {
            Button::new(("log.resolve", key), tr!("Resolve Conflict"))
                .variant(ButtonVariant::Default)
                .size(ControlSize::Small)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    place.emit(RowListEvent::Toggled, cx);
                })
        });
        let end = div()
            .debug_selector(move || format!("log.end-{key}"))
            .flex()
            .items_center()
            .gap(rems_from_px(10.))
            .children(resolve)
            .child(
                Label::new(time.clone())
                    .size(LabelSize::Small)
                    .tone(Tone::Muted),
            );
        row.detail(detail.clone(), Vec::new())
            .end(end)
            .into_any_element()
    }
}
