use std::time::Duration;

use agent_setup::{Agent, Link, Places, Plan, Server, SetupError};
use gpui::{
    App, AppContext, ClipboardItem, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    WeakEntity, Window, div, relative,
};
use language::{Text, tr};
use memory::{AgentId, Grant, Mode, Reach};
use settings_ui::{DialogHeader, Disclosure};
use sync_ui::dialog;
use ui::{Button, ButtonVariant, SegmentedControl, ThemeContext, rems_from_px};
use vault::{Snapshot, VaultPath};

use crate::{
    AgentMemory,
    agent_memory::sentence,
    connection::AgentProgram,
    plan_view::{plan_view, scrolled, text},
    reach::{ReachChanged, ReachTree, line},
    settings_page::label,
};

pub(crate) const WIDTH: f32 = 540.;
const TIME_COPIED: Duration = Duration::from_secs(2);
const MODES: [Mode; 2] = [Mode::Read, Mode::Suggest];
const MOST_NAMES: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Access,
    /// What changes in the agent, before it does.
    Setup,
    /// The person adds Pitaya to the agent.
    ByHand,
    Connected,
    Disconnect,
}

/// What one agent may do, and how to add Pitaya to it.
pub(crate) struct AgentDialog {
    agent: &'static Agent,
    id: AgentId,
    /// Nothing when the place of the app or of the vault has no name that a command can hold.
    setup: Option<(Server, Places)>,
    /// What the button of this step changes outside the vault. Nothing while that is not known.
    plan: Option<Result<Plan, SetupError>>,
    /// Which plan is the current one. A slower earlier plan does not replace it.
    plan_id: u64,
    shows_plan: bool,
    /// Why the last change outside the vault did not happen.
    problem: Option<SharedString>,
    work: Task<()>,
    is_busy: bool,
    memory: WeakEntity<AgentMemory>,
    is_connected: bool,
    /// What the person chose here and in `tree`. It counts once they connect or save.
    mode: Mode,
    tree: Entity<ReachTree>,
    step: Step,
    is_copied: bool,
    forgetting: Task<()>,
    focus: FocusHandle,
    /// Claude Code only. Blocks reading the vault directly. Off until the person turns it on.
    lock: bool,
    vault: std::path::PathBuf,
}

/// What an agent of this computer may do in its folders, and what that means.
pub(crate) fn mode_line(
    mode: Mode,
    memories: &VaultPath,
    cx: &App,
    choose: impl Fn(Mode, &mut App) + 'static,
) -> Div {
    let selected = MODES.iter().position(|other| *other == mode);
    let modes = SegmentedControl::new(
        "agents.mode",
        tr!("What It Can Do"),
        [tr!("Read"), tr!("Read and Suggest")],
        selected.unwrap_or_default(),
    )
    .on_select(move |index, _, cx| choose(MODES.get(index).copied().unwrap_or_default(), cx));
    let meaning = match mode {
        Mode::Read => tr!(
            "It reads the folders below, and writes only in “{memories}”, which you review \
             afterwards."
        ),
        Mode::Suggest => tr!(
            "It also suggests changes in the folders below, and you accept each one. In \
             “{memories}” it writes on its own, and you review it afterwards."
        ),
    };
    let part = div().flex().flex_col().gap(rems_from_px(8.));
    part.child(line(tr!("What It Can Do"), div().child(modes)))
        .child(dialog::note(meaning, cx))
}

/// Names some folders in a sentence.
pub(crate) fn names(folders: &[VaultPath]) -> String {
    let (named, rest) = match folders.len() > MOST_NAMES {
        true => folders.split_at(MOST_NAMES - 1),
        false => (folders, &[][..]),
    };
    let mut names: Vec<String> = named.iter().map(ToString::to_string).collect();
    if !rest.is_empty() {
        names.push(tr!("{others} more", others = rest.len()));
    }
    let last = names.pop().unwrap_or_default();
    match names.is_empty() {
        true => last,
        false => tr!("{names} and {last}", names = names.join(", ")),
    }
}

fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    cx: &Context<AgentDialog>,
    press: impl Fn(&mut AgentDialog, &mut Context<AgentDialog>) + 'static,
) -> Div {
    let button = Button::new(id, label)
        .variant(variant)
        .on_click(cx.listener(move |this, _, _, cx| press(this, cx)));
    div().debug_selector(|| id.to_owned()).child(button)
}

fn close(_: &mut AgentDialog, cx: &mut Context<AgentDialog>) {
    cx.emit(DismissEvent);
}

/// A label is cut at the end of its line, and this goes on in the next.
pub(crate) fn paragraph(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(cx.theme().colors.text_secondary)
        .line_height(relative(1.5))
        .child(text.into())
}

impl AgentDialog {
    pub fn new(
        agent: &'static Agent,
        id: AgentId,
        memory: &Entity<AgentMemory>,
        files: Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(memory, |_, _, cx| cx.notify()).detach();
        let state = memory.read(cx);
        let memories = state.settings().memory_folder().clone();
        let vault = state.vault().location().to_owned();
        let grant = state.settings().agents().get(&id).cloned();
        let program = cx.try_global::<AgentProgram>();
        let setup = program.and_then(|program| program.setup(&id, &vault));
        let is_connected = grant.is_some();
        let grant = grant.unwrap_or_else(|| Grant::new(Mode::Suggest, Reach::default()));
        let reach = grant.reach();
        let tree = cx.new(|cx| ReachTree::new(reach, files, memories, true, window, cx));
        cx.subscribe(&tree, |_, _, _: &ReachChanged, cx| cx.notify())
            .detach();
        let mut this = Self {
            agent,
            id,
            setup,
            plan: None,
            plan_id: 0,
            shows_plan: true,
            problem: None,
            work: Task::ready(()),
            is_busy: false,
            memory: memory.downgrade(),
            is_connected,
            mode: grant.mode,
            tree,
            step: Step::Access,
            is_copied: false,
            forgetting: Task::ready(()),
            focus: cx.focus_handle(),
            lock: false,
            vault,
        };
        this.show(Step::Access, cx);
        this
    }

    fn show(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        self.problem = None;
        self.make_plan(cx);
        cx.notify();
    }

    fn make_plan(&mut self, cx: &mut Context<Self>) {
        self.plan = None;
        self.plan_id += 1;
        let plan_id = self.plan_id;
        let (agent, step, lock) = (self.agent, self.step, self.lock);
        let vault = self.vault.clone();
        let id = self.id.as_str().to_owned();
        let Some((server, places)) = self.setup.clone() else {
            self.plan = Some(Err(SetupError::ByHand));
            return;
        };
        let plan = cx.background_spawn(async move {
            if agent.uses_cli() {
                let installed = places.cli();
                if step != Step::Disconnect && installed.is_none() {
                    return Err(SetupError::NoCli);
                }
                let command = installed
                    .or_else(|| agent_setup::command_in_skill(agent, &places))
                    .unwrap_or_else(|| "pitaya".into());
                let link = Link {
                    agent: id,
                    vault,
                    command,
                    lock,
                    server: server.name,
                };
                return match step {
                    Step::Disconnect => agent.disconnect_cli(&link, &places),
                    Step::Access | Step::Setup | Step::ByHand | Step::Connected => {
                        agent.connect_cli(&link, &places)
                    }
                };
            }
            match step {
                Step::Disconnect => agent.remove(&server.name, &places),
                Step::Access | Step::Setup | Step::ByHand | Step::Connected => {
                    agent.add(&server, &places)
                }
            }
        });
        self.work = cx.spawn(async move |this, cx| {
            let plan = plan.await;
            this.update(cx, |this, cx| {
                if this.plan_id != plan_id {
                    return;
                }
                this.plan = Some(plan);
                cx.notify();
            })
            .ok();
        });
    }

    /// Does what the plan says and then goes on, or says why not and looks again.
    fn apply_plan(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(Ok(plan)) = &self.plan else {
            return;
        };
        let plan = plan.clone();
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let applied = cx.background_spawn(async move { plan.apply() });
        self.work = cx.spawn(async move |this, cx| {
            let applied = applied.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match applied {
                    Ok(()) => then(this, cx),
                    Err(error) => {
                        log::error!("the settings of an agent did not change: {error}");
                        this.problem = Some(sentence(&error));
                        this.shows_plan = true;
                        this.make_plan(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn grant_access(&mut self, cx: &mut Context<Self>) {
        let (id, grant) = (
            self.id.clone(),
            Grant::new(self.mode, self.tree.read(cx).reach().clone()),
        );
        self.memory
            .update(cx, |memory, cx| memory.connect(id, grant, cx))
            .ok();
        self.is_connected = true;
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        match &self.plan {
            Some(Ok(_)) => self.apply_plan(
                |this, cx| {
                    this.grant_access(cx);
                    this.show(Step::Connected, cx);
                },
                cx,
            ),
            Some(Err(SetupError::NoCli)) => {}
            Some(Err(_)) => self.connect_by_hand(cx),
            None => {}
        }
    }

    fn connect_by_hand(&mut self, cx: &mut Context<Self>) {
        self.grant_access(cx);
        self.show(Step::ByHand, cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.grant_access(cx);
        cx.emit(DismissEvent);
    }

    /// The access ends first, whatever happens to the settings of the agent.
    fn disconnect(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.memory
            .update(cx, |memory, cx| memory.disconnect(id, cx))
            .ok();
        match &self.plan {
            Some(Ok(_)) => self.apply_plan(|_, cx| cx.emit(DismissEvent), cx),
            _ => cx.emit(DismissEvent),
        }
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.is_copied = true;
        self.forgetting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_COPIED).await;
            this.update(cx, |this, cx| {
                this.is_copied = false;
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn access(&self, cx: &Context<Self>) -> Vec<Div> {
        let this = cx.weak_entity();
        let mode = mode_line(
            self.mode,
            self.tree.read(cx).memories(),
            cx,
            move |mode, cx| {
                this.update(cx, |this, cx| {
                    this.mode = mode;
                    cx.notify();
                })
                .ok();
            },
        );
        // The agent lost its settings, or the app or the vault is in another place now.
        let is_old = self.is_connected && self.changes_agent();
        let old = is_old.then(|| {
            onboarding::pieces::caution(tr!("Its connection is out of date. See Setup."), cx).mt_0()
        });
        let mut parts = vec![mode, ReachTree::part(&self.tree, cx)];
        parts.extend(old);
        parts
    }

    fn changes_agent(&self) -> bool {
        matches!(&self.plan, Some(Ok(plan)) if *plan != Plan::Nothing)
    }

    fn setup(&self, cx: &Context<Self>) -> Vec<Div> {
        let is_done = matches!(&self.plan, Some(Ok(Plan::Nothing)));
        let done = is_done.then(|| {
            let name = label(self.agent);
            paragraph(tr!("{name} already has all that it needs."), cx)
        });
        let reader = self.agent.company;
        let reader = reader.unwrap_or(tr!("the company that runs its model").as_str());
        let mut parts = vec![paragraph(tr!("What it reads goes to {reader}."), cx)];
        parts.extend(done);
        if self.agent.id == "claude-code" {
            parts.push(self.lock_row(cx));
        }
        parts.extend(self.change(cx));
        parts
    }

    fn lock_row(&self, cx: &Context<Self>) -> Div {
        let on = self.lock;
        let this = cx.weak_entity();
        let button = Button::new(
            "agents.lock",
            if on {
                tr!("Direct Reading Blocked")
            } else {
                tr!("Block Direct Reading")
            },
        )
        .variant(ButtonVariant::Secondary)
        .on_click(move |_, _, cx| {
            this.update(cx, |this, cx| {
                this.lock = !this.lock;
                this.make_plan(cx);
                cx.notify();
            })
            .ok();
        });
        div()
            .debug_selector(|| "agents.lock".to_owned())
            .child(button)
    }

    /// What the agent gets or loses. It starts open, because the person agrees to exactly this.
    fn change(&self, cx: &Context<Self>) -> Option<Div> {
        let name = label(self.agent);
        let plan = match self.plan.as_ref()? {
            Ok(plan) => plan,
            Err(SetupError::ByHand) => return None,
            Err(SetupError::NoCli) => {
                return Some(paragraph(
                    tr!(
                        "Install the pitaya command first. Connect uses that command, not the app."
                    ),
                    cx,
                ));
            }
            Err(error) => {
                let what = sentence(error);
                let text = tr!("{what}. The next step has the lines to add yourself.");
                return Some(paragraph(text, cx));
            }
        };
        let home = &self.setup.as_ref()?.1.home;
        let content = scrolled(plan_view(plan, home, cx)?);
        if self.step == Step::Disconnect {
            return Some(content);
        }
        let this = cx.weak_entity();
        let label = tr!("What changes in {name}");
        let toggle = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.shows_plan = !this.shows_plan;
                cx.notify();
            })
            .ok();
        };
        let disclosure = Disclosure::new("agents.change", label, self.shows_plan, toggle);
        Some(
            div()
                .debug_selector(|| "agents.change".to_owned())
                .child(disclosure.child(content)),
        )
    }

    fn by_hand(&self, cx: &Context<Self>) -> Vec<Div> {
        let Some((server, _)) = &self.setup else {
            let reason =
                tr!("The place of the app or of the vault has no name that a command can hold.");
            return vec![paragraph(reason, cx).text_color(cx.theme().colors.error_text)];
        };
        if self.agent.uses_cli() {
            let command = self
                .setup
                .as_ref()
                .and_then(|(_, places)| places.cli())
                .and_then(|path| path.to_str().map(str::to_owned))
                .unwrap_or_else(|| "pitaya".to_owned());
            let vault = self.vault.to_str().unwrap_or("");
            let skill = agent_setup::skill_text_for(&command, self.id.as_str(), vault);
            let label = if self.is_copied {
                tr!("Copied")
            } else {
                tr!("Copy Skill")
            };
            let copied = skill.clone();
            let copy = button("agents.copy", label, ButtonVariant::Secondary, cx, {
                move |this, cx| this.copy(copied.clone(), cx)
            });
            return vec![
                paragraph(tr!("Save this skill where the agent reads skills."), cx),
                scrolled(text(skill, cx)),
                div().flex().child(copy),
                self.next(cx),
            ];
        }
        let (what, label, code) = match self.agent.by_hand(server) {
            (Some(command), _) => (
                tr!("Run this command once in a terminal."),
                tr!("Copy Command"),
                command,
            ),
            (None, lines) => (
                tr!("Add these lines to its settings for MCP servers."),
                tr!("Copy Settings"),
                lines,
            ),
        };
        let label = if self.is_copied { tr!("Copied") } else { label };
        let copied = code.clone();
        let copy = button("agents.copy", label, ButtonVariant::Secondary, cx, {
            move |this, cx| this.copy(copied.clone(), cx)
        });
        vec![
            paragraph(what, cx),
            scrolled(text(code, cx)),
            div().flex().child(copy),
            self.next(cx),
        ]
    }

    fn next(&self, cx: &App) -> Div {
        let name = label(self.agent);
        paragraph(
            tr!("Open a new conversation in {name}, so that it finds your vault."),
            cx,
        )
    }

    fn farewell(&self, cx: &Context<Self>) -> Vec<Div> {
        let access = tr!("It loses its access now. The memories that it wrote stay in your vault.");
        let mut parts = vec![paragraph(access, cx)];
        if let (Some(Err(_)), Some((server, _))) = (&self.plan, &self.setup) {
            let (server, name) = (&server.name, label(self.agent));
            let rest = tr!(
                "The server “{server}” stays in the settings of {name} until you remove it \
                 there. It does nothing anymore."
            );
            parts.push(paragraph(rest, cx));
        }
        parts.extend(self.change(cx).filter(|_| matches!(self.plan, Some(Ok(_)))));
        parts
    }

    fn answers(&self, cx: &Context<Self>) -> Div {
        use ButtonVariant::{Default as Primary, Destructive, Ghost};
        let row = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(rems_from_px(8.));
        let cancel = |label: Text| button("agents.cancel", label, Ghost, cx, close);
        type Press = fn(&mut AgentDialog, &mut Context<AgentDialog>);
        let answer = |id: &'static str, label: Text, variant, waits, press: Press| {
            let button = Button::new(id, label)
                .variant(variant)
                .disabled(waits)
                .on_click(cx.listener(move |this, _, _, cx| press(this, cx)));
            div().debug_selector(|| id.to_owned()).child(button)
        };
        let missing_cli = matches!(self.plan, Some(Err(SetupError::NoCli)));
        match self.step {
            Step::Access if self.is_connected => row
                .child(button(
                    "agents.disconnect",
                    tr!("Disconnect…"),
                    Destructive,
                    cx,
                    |this, cx| this.show(Step::Disconnect, cx),
                ))
                .child(button(
                    "agents.setup",
                    tr!("Setup…"),
                    Ghost,
                    cx,
                    |this, cx| this.show(Step::Setup, cx),
                ))
                .child(div().flex_1())
                .child(cancel(tr!("Cancel")))
                .child(answer(
                    "agents.save",
                    tr!("Save"),
                    Primary,
                    false,
                    Self::save,
                )),
            Step::Access => row.child(cancel(tr!("Cancel"))).child(answer(
                "agents.continue",
                tr!("Continue"),
                Primary,
                false,
                |this, cx| this.show(Step::Setup, cx),
            )),
            Step::Setup => {
                let can_choose = matches!(self.plan, Some(Ok(_)));
                let by_hand = can_choose.then(|| {
                    button(
                        "agents.by-hand",
                        tr!("Set It Up Myself"),
                        Ghost,
                        cx,
                        Self::connect_by_hand,
                    )
                });
                let (label, is_off) = match self.is_connected {
                    true => {
                        let is_done = matches!(&self.plan, Some(Ok(Plan::Nothing)));
                        (tr!("Update Connection"), is_done)
                    }
                    false => (tr!("Connect"), false),
                };
                let is_off = is_off || self.is_busy || missing_cli;
                row.children(by_hand)
                    .child(div().flex_1())
                    .child(button("agents.back", tr!("Back"), Ghost, cx, |this, cx| {
                        this.show(Step::Access, cx);
                    }))
                    .child(answer(
                        "agents.connect",
                        label,
                        Primary,
                        is_off,
                        Self::connect,
                    ))
            }
            Step::ByHand | Step::Connected => row.child(answer(
                "agents.done",
                tr!("Done"),
                Primary,
                self.is_busy,
                close,
            )),
            // Without the plan, the settings of the agent would keep Pitaya and nobody would know.
            Step::Disconnect => row.child(cancel(tr!("Cancel"))).child(answer(
                "agents.disconnect-now",
                tr!("Disconnect"),
                Destructive,
                self.is_busy || self.plan.is_none(),
                Self::disconnect,
            )),
        }
    }
}

impl EventEmitter<DismissEvent> for AgentDialog {}

impl Focusable for AgentDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AgentDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let memory = self.memory.upgrade();
        let memory = memory.map(|memory| memory.read(cx));
        let problem = memory
            .and_then(AgentMemory::problem)
            .or(self.problem.as_ref())
            .cloned();
        let name = label(self.agent);
        let (title, content) = match self.step {
            Step::Access if self.is_connected => (name.to_owned(), self.access(cx)),
            Step::Access => (tr!("Connect {name}"), self.access(cx)),
            Step::Setup => (tr!("Set Up {name}"), self.setup(cx)),
            Step::ByHand => (tr!("Add Pitaya to {name}"), self.by_hand(cx)),
            Step::Connected => (tr!("{name} Connected"), vec![self.next(cx)]),
            Step::Disconnect => (tr!("Disconnect {name}?"), self.farewell(cx)),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(title, move |_, cx| {
            this.update(cx, close).ok();
        });
        div()
            .id("agent-dialog")
            .track_focus(&self.focus)
            .debug_selector(|| "agent-dialog".to_owned())
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .px(rems_from_px(22.))
            .pt(rems_from_px(14.))
            .pb(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .child(header)
            .children(content)
            .children(
                problem
                    .map(|problem| paragraph(problem, cx).text_color(cx.theme().colors.error_text)),
            )
            .child(self.answers(cx))
    }
}
