use gpui::{
    AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, WeakEntity, Window, div,
};
use language::tr;
use ui::{Button, IconName};
use workspace::{
    ActiveItem, IdTaken, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace, Workspace,
};

use crate::{AgentMemory, MemoryPage};

/// How much waits for the person. It shows nothing when nothing does.
struct AgentStatus {
    memory: WeakEntity<AgentMemory>,
    workspace: WeakEntity<Workspace>,
    _follow: Subscription,
}

pub(crate) fn register(cx: &mut gpui::App) -> Result<(), IdTaken> {
    let kind = StatusItemKind::new("agents", StatusPlace::End, |place, _, cx| {
        let memory = AgentMemory::of(&place.vault, cx);
        cx.new(|cx| AgentStatus {
            _follow: cx.observe(&memory, |_, _, cx| cx.notify()),
            memory: memory.downgrade(),
            workspace: place.workspace,
        })
    });
    StatusItemKinds::add(kind, cx)
}

impl StatusItem for AgentStatus {
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
}

impl Render for AgentStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let memory = self.memory.upgrade();
        let count = memory.map_or(0, |memory| memory.read(cx).inbox().count());
        let item = div().flex().debug_selector(|| "agents.status".into());
        if count == 0 {
            return item;
        }
        let workspace = self.workspace.clone();
        item.child(
            Button::status_item("agents-status", tr!("{count} to review"))
                .icon(IconName::ListChecklist)
                .on_click(move |_, window, cx| {
                    workspace
                        .update(cx, |workspace, cx| MemoryPage::open(workspace, window, cx))
                        .ok();
                }),
        )
    }
}
