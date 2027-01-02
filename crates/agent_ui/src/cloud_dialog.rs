//! What an agent on another machine may do, and the line that lets it in.

use gpui::{
    App, AppContext, ClipboardItem, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, div,
};
use language::tr;
use memory::Reach;
use settings_ui::DialogHeader;
use sync_client::{AgentAccess, AgentChange, AgentGrant, AgentMode};
use sync_ui::{
    dialog::{self, press, quiet_button},
    form::button,
};
use ui::{
    Button, ButtonVariant, ControlSize, Label, SegmentedControl, TextField, ThemeContext,
    rems_from_px,
};
use vault::{Snapshot, VaultPath};
use zeroize::Zeroizing;

use crate::{
    AgentMemory,
    agent_dialog::names,
    cloud::{self, Known, Remote},
    reach::{ReachChanged, ReachTree, line},
};

const WIDTH: f32 = 460.;
const FIELD_WIDTH: f32 = 260.;
const VARIABLE: &str = "PITAYA_AGENT";
const MODES: [AgentMode; 2] = [AgentMode::Read, AgentMode::Edit];

/// Tells the page to read the accesses again.
pub(crate) struct AccessesChanged;

/// Why a change did not work whose dialog has closed.
pub(crate) struct NotChanged(pub SharedString);

/// Asks the page to show what the agent did in the notes.
pub(crate) struct ChangesAsked;

enum Step {
    Access,
    /// `is_leaving` once the person wanted to go without a copy.
    Line {
        line: Zeroizing<String>,
        is_copied: bool,
        is_leaving: bool,
    },
    End,
}

pub(crate) struct CloudDialog {
    remote: Remote,
    memory: WeakEntity<AgentMemory>,
    known: Option<AgentAccess>,
    memories: VaultPath,
    can_edit: bool,
    /// Who made the access, when only they can change it.
    creator: Option<String>,
    restricted: Vec<VaultPath>,
    focus: FocusHandle,
    name: Entity<TextField>,
    mode: AgentMode,
    tree: Entity<ReachTree>,
    step: Step,
    is_busy: bool,
    problem: Option<SharedString>,
    _changes: Subscription,
}

impl EventEmitter<DismissEvent> for CloudDialog {}
impl EventEmitter<AccessesChanged> for AgentMemory {}
impl EventEmitter<NotChanged> for AgentMemory {}
impl EventEmitter<ChangesAsked> for CloudDialog {}

impl Focusable for CloudDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.step {
            Step::Access => self.name.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl CloudDialog {
    pub fn new(
        remote: Remote,
        server: &Known,
        known: Option<AgentAccess>,
        files: Snapshot,
        memory: &Entity<AgentMemory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let can_edit = server.can_edit;
        let creator = known
            .as_ref()
            .and_then(|access| server.other_creator(access));
        let grant = known.as_ref().map(|access| &access.grant);
        // The settings of this computer may name another folder than those of who made the access.
        let memories = grant
            .and_then(|grant| cloud::parse(&grant.memory_folder))
            .unwrap_or_else(|| memory.read(cx).settings().memory_folder().clone());
        let reach = grant.map_or(Reach::These(Vec::new()), cloud::reach_of);
        let mode = grant.map(|grant| grant.mode).unwrap_or_default();
        let title = grant.map_or_else(
            || tr!("Cloud Agent").to_string(),
            |grant| grant.name.clone(),
        );
        let name = cx.new(|cx| TextField::new(tr!("Name"), window, cx));
        name.update(cx, |name, cx| name.set_text(&title, cx));
        let tree = {
            let memories = memories.clone();
            cx.new(|cx| ReachTree::new(reach, files, memories, can_edit, window, cx))
        };
        let changes = cx.subscribe(&tree, |_, _, _: &ReachChanged, cx| cx.notify());
        Self {
            remote,
            memory: memory.downgrade(),
            known,
            memories,
            can_edit,
            creator,
            restricted: server.restricted.clone(),
            focus: cx.focus_handle(),
            name,
            mode,
            tree,
            step: Step::Access,
            is_busy: false,
            problem: None,
            _changes: changes,
        }
    }

    fn grant(&self, cx: &App) -> AgentGrant {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        AgentGrant {
            name: if name.is_empty() {
                tr!("Cloud Agent").to_string()
            } else {
                name
            },
            mode: self.mode,
            folders: cloud::folders_of(self.tree.read(cx).reach()),
            memory_folder: self.known.as_ref().map_or_else(
                || cloud::on_server(&self.memories),
                |access| access.grant.memory_folder.clone(),
            ),
        }
    }

    fn ask<R: Send + 'static>(
        &mut self,
        ask: impl FnOnce(Remote) -> Result<R, String> + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let remote = self.remote.clone();
        let answer = cx.background_spawn(async move { ask(remote) });
        let memory = self.memory.clone();
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let failure = answer.as_ref().err().cloned();
            let shown = this.update(cx, |this, cx| {
                this.is_busy = false;
                match answer {
                    Ok(answer) => {
                        then(this, answer, cx);
                    }
                    Err(problem) => this.problem = Some(problem.into()),
                }
                cx.notify();
            });
            memory
                .update(cx, |_, cx| match failure {
                    None => cx.emit(AccessesChanged),
                    Some(problem) if shown.is_err() => cx.emit(NotChanged(problem.into())),
                    Some(_) => {}
                })
                .ok();
        })
        .detach();
    }

    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let grant = self.grant(cx);
        match self.known.clone() {
            Some(access) => {
                let change = AgentChange::between(&access.grant, &grant);
                self.ask(
                    move |remote| remote.change(&access.id, &change),
                    |_, _, cx| cx.emit(DismissEvent),
                    cx,
                );
            }
            None => self.ask(
                move |remote| remote.create(&grant),
                |this, created, _| {
                    this.step = Step::Line {
                        line: created.line,
                        is_copied: false,
                        is_leaving: false,
                    };
                },
                cx,
            ),
        }
    }

    fn end(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(access) = self.known.clone() {
            self.ask(
                move |remote| remote.end(&access.id),
                |_, (), cx| cx.emit(DismissEvent),
                cx,
            );
        }
    }

    fn access(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut parts = vec![line(
            tr!("Name"),
            div().w(rems_from_px(FIELD_WIDTH)).child(self.name.clone()),
        )];
        if self.can_edit {
            let selected = MODES.iter().position(|mode| *mode == self.mode);
            let this = cx.weak_entity();
            let modes = SegmentedControl::new(
                "agents.cloud-mode",
                tr!("What It Can Do"),
                [tr!("Read"), tr!("Read and Edit")],
                selected.unwrap_or(usize::MAX),
            )
            .on_select(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.mode = MODES.get(index).copied().unwrap_or_default();
                    cx.notify();
                })
                .ok();
            });
            let memories = &self.memories;
            let meaning = match self.mode {
                AgentMode::Read => {
                    tr!("It reads the folders below, and writes only in “{memories}”.")
                }
                AgentMode::Unknown => {
                    tr!("This access was changed by a newer Pitaya. Choose one to replace that.")
                        .to_string()
                }
                AgentMode::Edit => tr!("It also creates, changes, moves and deletes notes in the \
                                        folders below, without asking you. Version history keeps \
                                        earlier versions.")
                .to_string(),
            };
            parts.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .child(line(tr!("What It Can Do"), div().child(modes)))
                    .child(dialog::note(meaning, cx)),
            );
        }
        let reach = self.tree.read(cx).reach();
        let mut closed = self.restricted.clone();
        closed.retain(|path| reach.touches(path));
        let closed = (!closed.is_empty()).then(|| {
            let words = tr!(
                "This includes {closed}, which only some people can open.",
                closed = names(&closed)
            );
            onboarding::pieces::caution(words, cx).mt_0()
        });
        parts.push(ReachTree::part(&self.tree, cx).children(closed));
        parts
    }

    fn line(&self, line: &str, cx: &Context<Self>) -> Vec<Div> {
        let colors = &cx.theme().colors;
        let shown = line.split(' ').take(2).collect::<Vec<_>>().join(" ");
        let field = div()
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(colors.settings_group_border)
            .bg(colors.settings_group)
            .px(rems_from_px(12.))
            .py(rems_from_px(8.))
            .child(Label::new(format!("{shown} ••••••••••••")));
        let step = |number: &'static str, text: String| {
            div()
                .flex()
                .gap(rems_from_px(8.))
                .child(dialog::note(number, cx).flex_none().w(rems_from_px(14.)))
                .child(dialog::note(text, cx).flex_1().min_w_0())
        };
        vec![
            dialog::note(
                tr!(
                    "This line lets the agent in, so keep it like a password. Pitaya does not \
                     save it and cannot show it again."
                ),
                cx,
            ),
            field,
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(6.))
                .child(step(
                    "1.",
                    tr!("Where the agent runs, set the variable {VARIABLE} to this line."),
                ))
                .child(step(
                    "2.",
                    tr!("Start a new conversation there. Open ones do not get it.").to_string(),
                ))
                .child(step(
                    "3.",
                    tr!("The agent says “Not used yet” in the settings until the line works.")
                        .to_string(),
                )),
        ]
    }

    fn copy(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Step::Line {
            line, is_copied, ..
        } = &mut self.step
        {
            cx.write_to_clipboard(ClipboardItem::new_string(line.to_string()));
            *is_copied = true;
            cx.notify();
        }
    }

    /// Whether the dialog may close. The line cannot be shown again, so the first try without a copy
    /// only says so.
    pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        match &mut self.step {
            Step::Line {
                is_copied: false,
                is_leaving,
                ..
            } if !*is_leaving => {
                *is_leaving = true;
                cx.notify();
                false
            }
            // The access is being made, and its line would be lost.
            Step::Access => !(self.is_busy && self.known.is_none()),
            _ => true,
        }
    }

    fn leave(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(cx) {
            cx.emit(DismissEvent);
        }
    }

    /// Leads to the notes that the agent changed.
    fn changes(&self, is_off: bool, cx: &Context<Self>) -> Div {
        let show = press(cx, |_: &mut Self, _, cx| {
            cx.emit(ChangesAsked);
            cx.emit(DismissEvent);
        });
        let show = Button::new("agents.changes", tr!("See Changes…"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .disabled(is_off)
            .on_click(move |_, window, cx| show(window, cx));
        div()
            .debug_selector(|| "agents.changes".to_owned())
            .child(show)
    }

    /// What the person can see of an access that they cannot change here.
    fn fixed(&self, access: &AgentAccess, cx: &Context<Self>) -> Vec<Div> {
        let why = match &self.creator {
            Some(creator) => {
                tr!("Only {creator}, who made it, can change this access. You can end it.")
            }
            None => tr!("This server cannot change an access. End it and create another one.")
                .to_string(),
        };
        vec![
            div().child(Label::new(cloud::state(access))),
            dialog::note(why, cx),
            line(tr!("What It Did"), self.changes(false, cx)),
        ]
    }
}

impl Render for CloudDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !matches!(self.step, Step::Access) && window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let leave = || press(cx, Self::leave);
        let cancel = || quiet_button("agents.cancel", tr!("Cancel"), false, leave());
        let end = || {
            let ask = press(cx, |this: &mut Self, window, cx| {
                this.step = Step::End;
                window.focus(&this.focus, cx);
                cx.notify();
            });
            quiet_button("agents.end", tr!("End Access…"), self.is_busy, ask)
        };
        let name = self.known.as_ref().map(|access| &access.grant.name);
        let name = name.cloned().unwrap_or_default();
        let (title, parts, footer) = match (&self.step, &self.known) {
            (Step::Access, Some(access)) if self.creator.is_some() || !self.can_edit => {
                let done = button("agents.done", tr!("Done"), true, false, leave());
                let footer = dialog::footer(Some(end()), [done]);
                (name, self.fixed(access, cx), footer)
            }
            (Step::Access, known) => {
                let (title, action) = match known {
                    Some(_) => (name, tr!("Save")),
                    None => (tr!("New Cloud Agent").to_string(), tr!("Create Access")),
                };
                let is_same = known.as_ref().is_some_and(|access| {
                    AgentChange::between(&access.grant, &self.grant(cx)).is_empty()
                });
                let is_off = self.is_busy || is_same;
                let mut parts = self.access(cx);
                if known.is_some() {
                    parts.push(line(tr!("What It Did"), self.changes(!is_same, cx)));
                }
                let save = button("agents.save", action, true, is_off, press(cx, Self::save));
                let end = known.is_some().then(end);
                (title, parts, dialog::footer(end, [cancel(), save]))
            }
            (
                Step::Line {
                    line,
                    is_copied,
                    is_leaving,
                },
                _,
            ) => {
                let label = if *is_copied {
                    tr!("Copied")
                } else {
                    tr!("Copy Line")
                };
                let copy = press(cx, Self::copy);
                let copy = button("agents.copy-line", label, !is_copied, false, copy);
                let (is_lost, done) = match *is_leaving && !is_copied {
                    true => (true, tr!("Close Anyway")),
                    false => (false, tr!("Done")),
                };
                let done = button("agents.done", done, *is_copied, false, leave());
                let mut parts = self.line(line, cx);
                parts.extend(is_lost.then(|| {
                    let words = tr!(
                        "You have not copied the line. Without it, no agent can use this access."
                    );
                    onboarding::pieces::caution(words, cx)
                        .mt_0()
                        .debug_selector(|| "agents.line-is-lost".to_owned())
                }));
                let footer = dialog::footer(None, [copy, done]);
                (tr!("Let the Agent In").to_string(), parts, footer)
            }
            (Step::End, _) => {
                let note = tr!(
                    "It stops at once, and its line never works again. What it wrote stays. If \
                     you want to undo that, do it first: it is not possible here afterwards."
                );
                let now = press(cx, Self::end);
                let now = button("agents.end-now", tr!("End Access"), true, self.is_busy, now);
                (
                    tr!("End Access of “{name}”?"),
                    vec![dialog::note(note, cx)],
                    dialog::footer(Some(self.changes(self.is_busy, cx)), [cancel(), now]),
                )
            }
        };
        let leave = leave();
        dialog::body(WIDTH)
            .track_focus(&self.focus)
            .debug_selector(|| "cloud-dialog".to_owned())
            .child(DialogHeader::new(title, leave))
            .children(parts)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(footer)
    }
}
