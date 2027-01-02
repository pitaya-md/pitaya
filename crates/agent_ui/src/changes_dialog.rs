//! The notes that an agent on another machine changed, and how a person takes that back.

use gpui::{
    AnyElement, App, AsyncApp, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use language::{Text, tr};
use live_index::title;
use settings_ui::{DialogHeader, run_in_vault_window};
use sync::SyncPath;
use sync_client::{AgentAccess, AgentChange, AgentMode};
use sync_ui::{
    VaultSync,
    dialog::{self, press, quiet_button},
    form::button,
};
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, Label, LabelSize, ThemeContext, Tone,
    rems_from_px,
};
use vault::VaultPath;
use workspace::actions::OpenFile;

use crate::{
    cloud::{Remote, ago},
    cloud_dialog::AccessesChanged,
    undo::{AgentWork, Changed, Left, Outcome},
};

const WIDTH: f32 = 500.;
/// About seven notes.
const LIST_HEIGHT: f32 = 410.;

enum Step {
    Changes,
    Confirm,
    Result,
}

struct Row {
    note: Changed,
    is_undone: bool,
}

pub(crate) struct ChangesDialog {
    remote: Remote,
    access: AgentAccess,
    /// Who made the access, when only they can change it.
    creator: Option<String>,
    sync: Option<Entity<VaultSync>>,
    focus: FocusHandle,
    step: Step,
    /// Nothing until the notes are read.
    rows: Option<Vec<Row>>,
    is_busy: bool,
    problem: Option<SharedString>,
}

impl EventEmitter<DismissEvent> for ChangesDialog {}
impl EventEmitter<AccessesChanged> for ChangesDialog {}

impl Focusable for ChangesDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Row {
    fn new(note: Changed) -> Self {
        Self {
            note,
            is_undone: false,
        }
    }

    fn can_be_undone(&self) -> bool {
        !self.is_undone
            && matches!(
                self.note.left,
                None | Some(Left::Arriving | Left::Failed(_))
            )
    }

    /// What the agent did, where the note is, and when.
    fn detail(&self) -> String {
        let note = &self.note.note;
        let is_new = note
            .runs
            .last()
            .is_some_and(|run| run.start == sync_client::RunStart::Created);
        let moved_from = note
            .moved_from
            .as_ref()
            .and_then(|path| VaultPath::parse(path.as_str()).ok());
        let did = match (&moved_from, self.is_undone) {
            _ if note.is_deleted && self.is_undone => tr!("Deleted, now back").to_string(),
            _ if note.is_deleted => tr!("Deleted").to_string(),
            _ if is_new && self.is_undone => tr!("Created, now in Deleted Notes").to_string(),
            _ if is_new => tr!("Created").to_string(),
            (Some(from), false) if from.parent() == self.note.path.parent() => {
                tr!("Renamed from “{from}”", from = title(from))
            }
            (Some(from), false) => tr!("Moved from {from}", from = folder(from)),
            (Some(_), true) => tr!("Moved back").to_string(),
            (None, _) => match note.runs.len() {
                0 | 1 => tr!("Changed").to_string(),
                count => tr!("Changed {count} times"),
            },
        };
        let when = note.changed_at.filter(|_| !self.is_undone).map(ago);
        let parts = [Some(did), Some(folder(&self.note.path)), when];
        parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }
}

fn folder(path: &VaultPath) -> String {
    let parent = path.parent().filter(|parent| !parent.is_root());
    parent.map_or_else(
        || tr!("the top of the vault").to_string(),
        |path| path.to_string(),
    )
}

impl ChangesDialog {
    pub fn new(
        remote: Remote,
        access: AgentAccess,
        creator: Option<String>,
        sync: Option<Entity<VaultSync>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            remote,
            access,
            creator,
            sync,
            focus: cx.focus_handle(),
            step: Step::Changes,
            rows: None,
            is_busy: false,
            problem: None,
        };
        this.look(cx);
        this
    }

    fn work(&mut self, cx: &mut Context<Self>) -> Option<AgentWork> {
        let sync = self.sync.as_ref();
        let work = sync.and_then(|sync| AgentWork::of(sync, self.access.id.clone(), cx));
        if work.is_none() {
            self.problem = Some(tr!("Sync has to run on this computer for this.").into());
            cx.notify();
        }
        work
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(work) = self.work(cx) else {
            return;
        };
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let changed = work.look(cx).await;
            this.update(cx, |this, cx| {
                match changed {
                    Ok(changed) => {
                        this.rows = Some(changed.into_iter().map(Row::new).collect());
                    }
                    Err(problem) => this.problem = Some(problem.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn stops_first(&self) -> bool {
        self.access.grant.mode == AgentMode::Edit && self.creator.is_none()
    }

    /// The undo goes on when the dialog closes, because half of it would leave links that lead
    /// nowhere.
    fn undo(&mut self, chosen: Vec<SyncPath>, is_all: bool, cx: &mut Context<Self>) {
        let Some(work) = self.work(cx).filter(|_| !self.is_busy) else {
            return;
        };
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let stop = (is_all && self.stops_first()).then(|| {
            let (remote, id) = (self.remote.clone(), self.access.id.clone());
            let change = AgentChange {
                mode: Some(AgentMode::Read),
                ..AgentChange::default()
            };
            cx.background_executor()
                .spawn(async move { remote.change(&id, &change) })
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let stopped = match stop {
                Some(stop) => stop.await.map(Some),
                None => Ok(None),
            };
            let outcomes = match stopped {
                Ok(access) => {
                    this.update(cx, |this, cx| {
                        if let Some(access) = access {
                            this.access = access;
                            cx.emit(AccessesChanged);
                        }
                    })
                    .ok();
                    work.undo(chosen, cx).await
                }
                Err(problem) => Err(problem),
            };
            if let Err(problem) = &outcomes {
                log::error!("the changes of an agent were not undone: {problem}");
            }
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match outcomes {
                    Ok(outcomes) => this.show(outcomes, is_all),
                    Err(problem) => {
                        this.step = Step::Changes;
                        this.problem = Some(problem.into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, outcomes: Vec<Outcome>, is_all: bool) {
        let Some(rows) = &mut self.rows else {
            return;
        };
        for outcome in outcomes {
            let row = rows
                .iter_mut()
                .find(|row| row.note.note.path == outcome.was);
            if let Some(row) = row {
                row.is_undone = outcome.left.is_none();
                row.note.path = outcome.path;
                row.note.left = outcome.left;
            }
        }
        if is_all {
            rows.sort_by_key(|row| row.is_undone);
            self.step = Step::Result;
        }
    }

    fn undo_all(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows.iter().flatten();
        let chosen = rows.filter(|row| row.can_be_undone());
        let chosen = chosen.map(|row| row.note.note.path.clone()).collect();
        self.undo(chosen, true, cx);
    }

    fn count(&self, is_counted: impl Fn(&Row) -> bool) -> usize {
        self.rows
            .iter()
            .flatten()
            .filter(|row| is_counted(row))
            .count()
    }

    fn row(&self, index: usize, row: &Row, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let small = |name: &'static str, label: Text| {
            let name = SharedString::from(format!("{name}-{}", row.note.note.path));
            Button::new(name, label)
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Small)
        };
        let end = if row.is_undone {
            Label::new(tr!("Undone"))
                .tone(Tone::Secondary)
                .size(LabelSize::Small)
                .into_any_element()
        } else if row.can_be_undone() {
            let path = row.note.note.path.clone();
            let undo = press(cx, move |this: &mut Self, _, cx| {
                this.undo(vec![path.clone()], false, cx);
            });
            small("agents.undo", tr!("Undo"))
                .disabled(self.is_busy)
                .on_click(move |_, window, cx| undo(window, cx))
                .into_any_element()
        } else {
            let path = row.note.path.clone();
            small("agents.open", tr!("Open Note"))
                .on_click(move |_, _, cx| {
                    let open = OpenFile(path.clone());
                    cx.defer(move |cx| run_in_vault_window(Box::new(open), cx));
                })
                .into_any_element()
        };
        let why = row.note.left.as_ref().map(|left| {
            div()
                .text_size(theme.metrics.font_size - px(1.))
                .text_color(Tone::Warning.color(theme))
                .child(left.to_string())
        });
        let selector = format!("agents.change-{}", row.note.note.path);
        let line = div()
            .debug_selector(move || selector)
            .flex()
            .items_center()
            .gap(rems_from_px(10.))
            .px(rems_from_px(12.))
            .py(rems_from_px(8.))
            .child(Icon::new(IconName::FileText))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(title(&row.note.path).to_owned()))
                    .child(dialog::note(row.detail(), cx))
                    .children(why),
            )
            .child(end);
        match index {
            0 => line,
            _ => line
                .border_t_1()
                .border_color(theme.colors.settings_group_border),
        }
        .into_any_element()
    }

    fn list(&self, cx: &Context<Self>) -> Div {
        let colors = &cx.theme().colors;
        let rows = self.rows.iter().flatten().enumerate();
        let rows: Vec<_> = rows.map(|(index, row)| self.row(index, row, cx)).collect();
        div()
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(colors.settings_group_border)
            .bg(colors.settings_group)
            .overflow_hidden()
            .child(
                div()
                    .id("agents.changes-list")
                    .max_h(rems_from_px(LIST_HEIGHT))
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    fn intro(&self) -> String {
        let name = &self.access.grant.name;
        match &self.rows {
            None if self.problem.is_some() => String::new(),
            None => tr!("Looking at what “{name}” did…"),
            Some(rows) if rows.is_empty() => {
                tr!("Nothing that “{name}” did is left in your notes.")
            }
            Some(_) => tr!(
                "What “{name}” did in your notes, the latest first. Undo keeps what you and \
                 others wrote."
            ),
        }
    }

    fn confirmation(&self, count: usize) -> Vec<String> {
        let name = &self.access.grant.name;
        let left = self.count(|row| !row.is_undone) - count;
        let mut words = vec![tr!(
            count,
            one: "{count} note goes back to how it was before “{name}”. What you and others \
                  wrote stays. If someone changed the same lines since then, it may be left for \
                  you to do by hand.",
            other: "{count} notes go back to how they were before “{name}”. What you and others \
                    wrote stays. A note whose lines someone changed since then may be left for \
                    you to do by hand."
        )];
        words.extend((left > 0).then(|| {
            tr!(
                left,
                one: "{left} note is not included. The list says why.",
                other: "{left} notes are not included. The list says why."
            )
        }));
        words.extend(match &self.creator {
            Some(creator) => Some(tr!(
                "Only {creator} can keep this agent from writing meanwhile."
            )),
            None => self.stops_first().then(|| {
                tr!("The access changes to Read first, so that nothing is written meanwhile.")
                    .to_string()
            }),
        });
        words.push(tr!("The current texts stay in version history.").to_string());
        words
    }
}

impl Render for ChangesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let leave = || press(cx, |_: &mut Self, _, cx| cx.emit(DismissEvent));
        let done = || button("agents.done", tr!("Done"), true, false, leave());
        let step = |step: fn() -> Step| {
            press(cx, move |this: &mut Self, _, cx| {
                this.step = step();
                cx.notify();
            })
        };
        let count = self.count(Row::can_be_undone);
        let has_rows = self.rows.as_ref().is_some_and(|rows| !rows.is_empty());
        let list = || has_rows.then(|| self.list(cx));
        let words = |text: String| (!text.is_empty()).then(|| dialog::note(text, cx));
        let (title, parts, footer) = match self.step {
            Step::Changes => {
                let all = (count > 1).then(|| {
                    let ask = step(|| Step::Confirm);
                    quiet_button("agents.undo-all", tr!("Undo All…"), self.is_busy, ask)
                });
                (
                    tr!("Changes").to_string(),
                    words(self.intro()).into_iter().chain(list()).collect(),
                    dialog::footer(all, [done()]),
                )
            }
            Step::Confirm => {
                let label = match self.is_busy {
                    true => tr!("Undoing…").to_string(),
                    false => tr!(count, one: "Undo {count} Note", other: "Undo {count} Notes"),
                };
                let undo = press(cx, Self::undo_all);
                let undo = button("agents.undo-now", label, true, self.is_busy, undo);
                let back = step(|| Step::Changes);
                let back = quiet_button("agents.cancel", tr!("Cancel"), self.is_busy, back);
                let words = self.confirmation(count).into_iter().filter_map(words);
                (
                    tr!("Undo Everything It Did?").to_string(),
                    words.collect::<Vec<Div>>(),
                    dialog::footer(None, [back, undo]),
                )
            }
            Step::Result => {
                let all = self.count(|_| true);
                let undone = self.count(|row| row.is_undone);
                let title = match all - undone {
                    0 => tr!("Everything Is Undone").to_string(),
                    _ => tr!("{undone} of {all} Notes Are Undone"),
                };
                let left = match all - undone {
                    0 => String::new(),
                    left => tr!(
                        left,
                        one: "{left} needs you. Open it and use its version history.",
                        other: "{left} need you. Open each one and use its version history."
                    ),
                };
                let access = match self.access.grant.mode {
                    AgentMode::Read => tr!("The access can only read now.").as_str(),
                    _ => "",
                };
                let text = format!("{left} {access}").trim().to_owned();
                (
                    title,
                    words(text).into_iter().chain(list()).collect(),
                    dialog::footer(None, [done()]),
                )
            }
        };
        dialog::body(WIDTH)
            .track_focus(&self.focus)
            .debug_selector(|| "changes-dialog".to_owned())
            .child(DialogHeader::new(title, leave()))
            .children(parts)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(footer)
    }
}
