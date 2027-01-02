use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity,
    Window, div,
};
use language::tr;
use live_index::title;
use notes_index::RenameReport;
use row_list::{Row, RowList, RowListEvent, RowPlace};
use ui::{Button, ButtonVariant, Label, LabelSize, Tone, rems_from_px};
use vault::VaultPath;
use workspace::Workspace;

const MOST_ROWS_SHOWN: usize = 6;

pub(crate) type Undo = Arc<dyn Fn(&mut Window, &mut App)>;

/// A link that a rename could not keep right.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftLink {
    pub note: VaultPath,
    pub reason: SharedString,
    index: usize,
}

pub(crate) fn left_links(report: &RenameReport) -> Vec<LeftLink> {
    let failed = report.failed.iter();
    let failed = failed.map(|failed| {
        (
            &failed.path,
            tr!("Not written: {reason}", reason = failed.reason),
        )
    });
    let unwritable = report.unwritable.iter();
    let unwritable = unwritable.map(|link| {
        let reason = tr!("{text} cannot name the file", text = link.text);
        (&link.path, reason)
    });
    let left = failed.chain(unwritable).enumerate();
    left.map(|(index, (note, reason))| LeftLink {
        note: note.clone(),
        reason: reason.into(),
        index,
    })
    .collect()
}

impl Row for LeftLink {
    type Key = usize;

    fn key(&self) -> Option<usize> {
        Some(self.index)
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        place
            .list_row(title(&self.note).to_owned())
            .detail(self.reason.clone(), Vec::new())
            .into_any_element()
    }
}

/// Says which notes still have links to the old name.
pub struct RenameReportView {
    outcome: String,
    count: usize,
    list: Entity<RowList<LeftLink>>,
    undo: Option<Undo>,
    _list_events: Subscription,
}

impl RenameReportView {
    pub(crate) fn new(
        outcome: String,
        left: Vec<LeftLink>,
        undo: Option<Undo>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let count = left.len();
        let list = cx.new(|cx| {
            let mut list = RowList::new(tr!("Links that were left"), cx).with_details();
            list.set_rows(left, "", cx);
            list
        });
        Self {
            _list_events: cx.subscribe(&list, move |_, _, event, cx| match event {
                RowListEvent::Opened(left) => {
                    let (workspace, note) = (workspace.clone(), left.note.clone());
                    cx.emit(DismissEvent);
                    cx.defer(move |cx| open(&workspace, note, cx));
                }
                RowListEvent::Left => cx.emit(DismissEvent),
                _ => {}
            }),
            outcome,
            count,
            list,
            undo,
        }
    }

    pub fn left<'a>(&self, cx: &'a App) -> &'a [LeftLink] {
        self.list.read(cx).rows()
    }
}

fn open(workspace: &WeakEntity<Workspace>, note: VaultPath, cx: &mut App) {
    let Some(window) = cx.active_window() else {
        return;
    };
    window
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(note, None, window, cx);
            })
        })
        .ok();
}

impl EventEmitter<DismissEvent> for RenameReportView {}

impl Focusable for RenameReportView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Render for RenameReportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match self.count {
            1 => tr!("One link still has the old name.").to_string(),
            count => tr!("{count} links still have the old name."),
        };
        let shown = self.count.min(MOST_ROWS_SHOWN) as f32;
        let height = ui::ListRow::height(true, cx) * shown;
        div()
            .w(rems_from_px(460.))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .child(
                div()
                    .child(Label::new(self.outcome.clone()).size(LabelSize::Large))
                    .child(Label::new(text).tone(Tone::Muted)),
            )
            .child(div().h(height).child(self.list.clone()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(rems_from_px(8.))
                    .children(self.undo.clone().map(|undo| {
                        Button::new("undo", tr!("Undo Rename"))
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(move |_, _, window, cx| {
                                cx.emit(DismissEvent);
                                let undo = undo.clone();
                                window.defer(cx, move |window, cx| undo(window, cx));
                            }))
                    }))
                    .child(
                        Button::new("done", tr!("Done"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
    }
}
