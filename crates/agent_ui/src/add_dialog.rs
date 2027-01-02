use agent_setup::AGENTS;
use gpui::{
    AnyElement, App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, div,
};
use language::tr;
use sync_ui::dialog;
use ui::{Icon, IconName, ThemeContext, rems_from_px};

use crate::settings_page::{icon, label};

pub(crate) enum Added {
    /// The agent with this id, on this computer.
    Here(&'static str),
    Cloud,
}

/// Asks which agent to let in.
pub(crate) struct AddDialog {
    /// The ids of the agents that are on this computer.
    present: Vec<&'static str>,
    connected: Vec<&'static str>,
    /// Why no agent on another machine can reach the vault.
    cloud_problem: Option<String>,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for AddDialog {}
impl EventEmitter<Added> for AddDialog {}

impl Focusable for AddDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AddDialog {
    pub fn new(
        present: Vec<&'static str>,
        connected: Vec<&'static str>,
        cloud_problem: Option<String>,
        cx: &Context<Self>,
    ) -> Self {
        Self {
            present,
            connected,
            cloud_problem,
            focus: cx.focus_handle(),
        }
    }

    fn way(
        id: &str,
        picture: IconName,
        name: &'static str,
        detail: String,
        added: impl Fn() -> Added + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let press = dialog::press(cx, move |_: &mut Self, _, cx| {
            cx.emit(added());
            cx.emit(DismissEvent);
        });
        let color = cx.theme().colors.text_secondary;
        let picture = Icon::new(picture).color(color);
        onboarding::pieces::way(format!("agents.add-{id}"), picture, name, detail, press, cx)
            .into_any_element()
    }
}

impl Render for AddDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let agents = AGENTS.iter();
        let mut agents: Vec<_> = agents
            .filter(|agent| !self.connected.contains(&agent.id))
            .collect();
        agents.sort_by_key(|agent| !self.present.contains(&agent.id));
        let here = agents.into_iter().map(|agent| {
            let detail = match (self.present.contains(&agent.id), agent.id) {
                (true, _) => tr!("Found on this computer"),
                (false, "other") => tr!("Any program that speaks MCP"),
                (false, _) => tr!("Not found on this computer"),
            };
            let id = agent.id;
            let added = move || Added::Here(id);
            Self::way(id, icon(agent), label(agent), detail.to_string(), added, cx)
        });
        let detail = self
            .cloud_problem
            .clone()
            .unwrap_or_else(|| tr!("Such as Claude Code on the web").to_string());
        let cloud = Self::way(
            "cloud",
            IconName::Cloud,
            tr!("Cloud Agent").as_str(),
            detail,
            || Added::Cloud,
            cx,
        );
        let here: Vec<_> = here.collect();
        dialog::body(dialog::WIDTH)
            .track_focus(&self.focus)
            .child(dialog::header(tr!("Add Agent"), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(2.))
                    .child(cloud)
                    .children(here),
            )
    }
}
