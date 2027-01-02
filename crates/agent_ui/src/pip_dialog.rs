use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Subscription, WeakEntity, Window,
};
use language::tr;
use memory::{AgentId, Grant, Mode};
use settings_ui::DialogHeader;
use sync_ui::{
    dialog::{self, press, quiet_button},
    form::button,
};
use vault::Snapshot;

use crate::{
    AgentMemory,
    agent_dialog::mode_line,
    reach::{ReachChanged, ReachTree},
};

const WIDTH: f32 = 460.;

/// What Pip may do. It is a part of the app, so there is nothing to connect.
pub(crate) struct PipDialog {
    id: AgentId,
    memory: WeakEntity<AgentMemory>,
    /// Nothing while Pip is off.
    given: Option<Grant>,
    mode: Mode,
    tree: Entity<ReachTree>,
    focus: FocusHandle,
    _changes: Subscription,
}

impl EventEmitter<DismissEvent> for PipDialog {}

impl Focusable for PipDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PipDialog {
    pub fn new(
        id: AgentId,
        memory: &Entity<AgentMemory>,
        files: Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = memory.read(cx).settings();
        let given = settings.agents().get(&id).cloned();
        let memories = settings.memory_folder().clone();
        let grant = given.clone().unwrap_or_default();
        let reach = grant.reach();
        let tree = cx.new(|cx| ReachTree::new(reach, files, memories, true, window, cx));
        let changes = cx.subscribe(&tree, |_, _, _: &ReachChanged, cx| cx.notify());
        Self {
            id,
            memory: memory.downgrade(),
            given,
            mode: grant.mode,
            tree,
            focus: cx.focus_handle(),
            _changes: changes,
        }
    }

    fn grant(&self, cx: &App) -> Grant {
        Grant::new(self.mode, self.tree.read(cx).reach().clone())
    }

    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (id, grant) = (self.id.clone(), self.grant(cx));
        self.memory
            .update(cx, |memory, cx| memory.connect(id, grant, cx))
            .ok();
        cx.emit(DismissEvent);
    }

    fn turn_off(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.memory
            .update(cx, |memory, cx| memory.disconnect(id, cx))
            .ok();
        cx.emit(DismissEvent);
    }
}

impl Render for PipDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let leave = || press(cx, |_: &mut Self, _, cx| cx.emit(DismissEvent));
        let (action, is_same, off) = match &self.given {
            Some(given) => {
                let is_same =
                    given.mode == self.mode && given.reach() == *self.tree.read(cx).reach();
                let off = press(cx, Self::turn_off);
                let off = quiet_button("agents.pip-off", tr!("Turn Off Pip"), false, off);
                (tr!("Save"), is_same, Some(off))
            }
            None => (tr!("Use Pip"), false, None),
        };
        let cancel = quiet_button("agents.cancel", tr!("Cancel"), false, leave());
        let save = button("agents.save", action, true, is_same, press(cx, Self::save));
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
        let about = tr!(
            "Pip answers in the right sidebar, with your memories and the notes that you attach. \
             What it reads goes to the company that runs its model. A folder that you give in a \
             conversation is not here, and ends with the conversation."
        );
        dialog::body(WIDTH)
            .track_focus(&self.focus)
            .debug_selector(|| "pip-dialog".to_owned())
            .child(DialogHeader::new("Pip", leave()))
            .child(dialog::note(about, cx))
            .child(mode)
            .child(ReachTree::part(&self.tree, cx))
            .child(dialog::footer(off, [cancel, save]))
    }
}
