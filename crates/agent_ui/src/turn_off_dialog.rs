use std::sync::Arc;

use agent_setup::{AGENTS, Agent, Places, Plan, SetupError};
use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div,
};
use language::{Text, tr};
use memory::AgentId;
use settings_ui::{DialogHeader, open_dialog};
use ui::{Button, ButtonVariant, Label, ThemeContext, rems_from_px};

use crate::{
    AgentMemory,
    agent_dialog::{WIDTH, paragraph},
    agent_memory::sentence,
    connection::AgentProgram,
    plan_view::plan_view,
    settings_page::label,
};

const TITLE: Text = tr!("Turn Off AI in This Vault?");

/// What Pitaya wrote for one agent, or why it cannot take that back.
#[derive(Clone)]
struct Trace {
    agent: &'static Agent,
    id: AgentId,
    /// The name of the server in the settings of the agent.
    server: Option<String>,
    plan: Result<Plan, Arc<SetupError>>,
}

/// Leaves what could not be taken out, with the reason, and answers with the agents that are done.
fn take_out(traces: &mut Vec<Trace>) -> Vec<AgentId> {
    let mut removed = Vec::new();
    traces.retain_mut(|trace| {
        let Ok(plan) = &trace.plan else {
            return true;
        };
        match plan.apply() {
            Ok(()) => {
                removed.push(trace.id.clone());
                false
            }
            Err(error) => {
                log::error!("Pitaya is still in the settings of {}: {error}", trace.id);
                trace.plan = Err(Arc::new(error));
                true
            }
        }
    });
    removed
}

/// For the page, which stays when the dialog is closed.
fn left_after(traces: &[Trace]) -> Option<SharedString> {
    let names: Vec<_> = traces.iter().map(|trace| label(trace.agent)).collect();
    (!names.is_empty()).then(|| {
        tr!(
            "Take Pitaya out of these settings yourself: {names}.",
            names = names.join(", ")
        )
        .into()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Asks,
    Works,
    /// Something is left that only the person can take out.
    Left,
}

/// Turns the feature off, and shows first what that changes outside the vault.
pub(crate) struct TurnOffDialog {
    memory: WeakEntity<AgentMemory>,
    places: Places,
    traces: Vec<Trace>,
    step: Step,
    problem: Option<SharedString>,
    focus: FocusHandle,
}

/// Asks only when an agent has something of this vault in its settings.
pub(crate) fn turn_off(memory: &Entity<AgentMemory>, window: &Window, cx: &mut App) {
    let Some(program) = cx.try_global::<AgentProgram>().cloned() else {
        memory.update(cx, |memory, cx| memory.set_on(false, cx));
        return;
    };
    let state = memory.read(cx);
    let vault = state.vault().location().to_owned();
    let connected: Vec<_> = state.settings().agents().keys().cloned().collect();
    let places = program.places().clone();
    let traces = cx.background_spawn(async move {
        let traces = AGENTS.iter().filter_map(|agent| {
            let id = AgentId::parse(agent.id).ok()?;
            let setup = program.setup(&id, &vault);
            let plan = match &setup {
                Some((server, places)) if agent.uses_cli() => {
                    let command = program
                        .places()
                        .cli()
                        .or_else(|| agent_setup::command_in_skill(agent, places))
                        .unwrap_or_else(|| "pitaya".into());
                    agent.disconnect_cli(
                        &agent_setup::Link {
                            agent: id.as_str().to_owned(),
                            vault: vault.clone(),
                            command,
                            lock: false,
                            server: server.name.clone(),
                        },
                        places,
                    )
                }
                Some((server, places)) => agent.remove(&server.name, places),
                None => Err(SetupError::ByHand),
            };
            let is_left = match &plan {
                Ok(plan) => *plan != Plan::Nothing,
                Err(_) => connected.contains(&id),
            };
            is_left.then(|| Trace {
                agent,
                id,
                server: setup.map(|(server, _)| server.name),
                plan: plan.map_err(Arc::new),
            })
        });
        traces.collect::<Vec<_>>()
    });
    let asked = memory.downgrade();
    let looking = window.spawn(cx, async move |cx| {
        let traces = traces.await;
        cx.update(|window, cx| {
            let Some(memory) = asked.upgrade() else {
                return;
            };
            if traces.is_empty() {
                memory.update(cx, |memory, cx| memory.set_on(false, cx));
                return;
            }
            let dialog = cx.new(|cx| TurnOffDialog {
                memory: memory.downgrade(),
                places,
                traces,
                step: Step::Asks,
                problem: None,
                focus: cx.focus_handle(),
            });
            open_dialog(TITLE, dialog, window, cx);
        })
        .ok();
    });
    memory.update(cx, |memory, _| memory.looking = looking);
}

impl TurnOffDialog {
    fn only_turn_off(&mut self, cx: &mut Context<Self>) {
        self.memory
            .update(cx, |memory, cx| memory.set_on(false, cx))
            .ok();
        cx.emit(DismissEvent);
    }

    /// The access ends first. Then each agent on its own, so that one that fails keeps no other. All of
    /// it goes on when the dialog or the window closes.
    fn turn_off_and_remove(&mut self, cx: &mut Context<Self>) {
        let Some(memory) = self.memory.upgrade() else {
            return;
        };
        let off = memory.update(cx, |memory, cx| memory.turn_off(cx));
        self.step = Step::Works;
        self.problem = None;
        cx.notify();
        let mut traces = self.traces.clone();
        cx.spawn(async move |this, cx| {
            if let Err(problem) = off.await {
                this.update(cx, |this, cx| {
                    this.step = Step::Asks;
                    this.problem = Some(problem);
                    cx.notify();
                })
                .ok();
                return;
            }
            let (removed, traces) = cx
                .background_spawn(async move {
                    let removed = take_out(&mut traces);
                    (removed, traces)
                })
                .await;
            memory.update(cx, |memory, cx| {
                for id in removed {
                    memory.disconnect(id, cx);
                }
                memory.set_left(left_after(&traces), cx);
            });
            this.update(cx, |this, cx| {
                this.traces = traces;
                match this.traces.is_empty() {
                    true => cx.emit(DismissEvent),
                    false => this.step = Step::Left,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What changes in the settings of each agent, word for word.
    fn changes(&self, cx: &App) -> Vec<Div> {
        let traces = self.traces.iter();
        let changes = traces.filter_map(|trace| {
            let plan = trace.plan.as_ref().ok()?;
            let change = plan_view(plan, &self.places.home, cx)?;
            let title = Label::new(label(trace.agent));
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .child(title)
                    .child(change),
            )
        });
        changes.collect()
    }

    fn left(&self, cx: &App) -> Vec<Div> {
        let traces = self.traces.iter();
        let left = traces.filter_map(|trace| {
            let error = trace.plan.as_ref().err()?;
            let name = label(trace.agent);
            let what = match &trace.server {
                Some(server) => tr!("Take the server “{server}” out of its settings yourself."),
                None => tr!("Take Pitaya out of its settings yourself.").to_string(),
            };
            let text = match &**error {
                SetupError::ByHand => tr!("{name}: Pitaya cannot change its settings. {what}"),
                error => format!("{name}: {}. {what}", sentence(error)),
            };
            Some(paragraph(text, cx))
        });
        left.collect()
    }

    fn answers(&self, cx: &Context<Self>) -> Div {
        type Press = fn(&mut TurnOffDialog, &mut Context<TurnOffDialog>);
        let waits = self.step == Step::Works;
        let answer = |id: &'static str, label: Text, variant, press: Press| {
            let button = Button::new(id, label)
                .variant(variant)
                .disabled(waits)
                .on_click(cx.listener(move |this, _, _, cx| press(this, cx)));
            div().debug_selector(|| id.to_owned()).child(button)
        };
        let row = div()
            .flex()
            .justify_end()
            .items_center()
            .gap(rems_from_px(8.));
        if self.step == Step::Left {
            return row.child(answer(
                "agents.off-done",
                tr!("Done"),
                ButtonVariant::Default,
                |_, cx| cx.emit(DismissEvent),
            ));
        }
        let cancel = answer(
            "agents.off-cancel",
            tr!("Cancel"),
            ButtonVariant::Ghost,
            |_, cx| {
                cx.emit(DismissEvent);
            },
        );
        let row = row.child(cancel);
        if self.traces.iter().all(|trace| trace.plan.is_err()) {
            return row.child(answer(
                "agents.off-only",
                tr!("Turn Off"),
                ButtonVariant::Default,
                Self::only_turn_off,
            ));
        }
        row.child(answer(
            "agents.off-only",
            tr!("Only Turn Off"),
            ButtonVariant::Secondary,
            Self::only_turn_off,
        ))
        .child(answer(
            "agents.off-remove",
            tr!("Turn Off and Remove"),
            ButtonVariant::Default,
            Self::turn_off_and_remove,
        ))
    }
}

impl EventEmitter<DismissEvent> for TurnOffDialog {}

impl Focusable for TurnOffDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TurnOffDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (left, changes) = (self.left(cx), self.changes(cx));
        let (title, text) = match self.step {
            Step::Left => (
                tr!("AI Is Off"),
                tr!(
                    "No agent on this computer can read or write in this vault. This is still in \
                     their settings, and does nothing while AI is off:"
                ),
            ),
            Step::Asks | Step::Works => (
                TITLE,
                tr!(
                    "Pip and every agent on this computer lose their access at once. Cloud \
                     agents keep theirs until you end it. The memories and what waits for your \
                     review stay in the vault."
                ),
            ),
        };
        let removes = (!changes.is_empty()).then(|| {
            paragraph(
                tr!(
                    "Pitaya can also take out what it wrote in the settings of these agents. \
                     Nothing else there changes, and you would connect them again to use them:"
                ),
                cx,
            )
        });
        let changes = (!changes.is_empty()).then(|| {
            div()
                .id("turn-off-changes")
                .max_h(rems_from_px(260.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(rems_from_px(12.))
                .children(changes)
        });
        let stays = (self.step != Step::Left && !left.is_empty())
            .then(|| paragraph(tr!("This stays, because only you can take it out:"), cx));
        let this = cx.weak_entity();
        let header = DialogHeader::new(title, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        let problem = self.problem.clone();
        div()
            .id("turn-off-dialog")
            .track_focus(&self.focus)
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .px(rems_from_px(22.))
            .pt(rems_from_px(14.))
            .pb(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .child(header)
            .child(paragraph(text, cx))
            .children(removes)
            .children(changes)
            .children(stays)
            .children(left)
            .children(
                problem
                    .map(|problem| paragraph(problem, cx).text_color(cx.theme().colors.error_text)),
            )
            .child(self.answers(cx))
    }
}
