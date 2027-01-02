use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Task,
    Window, div,
};
use language::tr;
use settings_ui::{SettingsSummary, VaultConfig, run_command};
use templates::{Library, Origin};
use ui::{Button, ButtonVariant, IconName, rems_from_px};

use crate::{NEW_TEMPLATE, OPEN_TEMPLATES};

/// How many templates the vault has, with the way to them.
pub(crate) struct TemplatesSummary {
    library: Library,
    /// All of them, and those of the team, once they are read.
    counts: Option<(usize, usize)>,
    reading: Task<()>,
    _activation: Subscription,
}

impl TemplatesSummary {
    pub fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            library: Library::new(config.read(cx).vault().clone()),
            counts: None,
            reading: Task::ready(()),
            // Templates change in the window of the vault.
            _activation: cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.read(cx);
                }
            }),
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let templates = cx.background_spawn(async move { library.templates() });
        self.reading = cx.spawn(async move |this, cx| {
            let templates = match templates.await {
                Ok(templates) => templates,
                Err(error) => {
                    log::warn!("the templates could not be counted: {error}");
                    return;
                }
            };
            let of_team = templates.iter();
            let of_team = of_team.filter(|template| template.source == Some(Origin::Team));
            let counts = (templates.len(), of_team.count());
            this.update(cx, |this, cx| {
                this.counts = Some(counts);
                cx.notify();
            })
            .ok();
        });
    }
}

impl Render for TemplatesSummary {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let title = match self.counts {
            Some((0, _)) => tr!("No templates yet").to_string(),
            Some((count, _)) => tr!(count, one: "{count} template", other: "{count} templates"),
            None => tr!("Templates").to_string(),
        };
        let detail = match self.counts {
            Some((all, team)) if team > 0 => {
                tr!("{own} in this vault · {team} of the team", own = all - team)
            }
            _ => tr!("Starting points for new notes").to_string(),
        };
        let summary = SettingsSummary::new(title, detail)
            .icon(IconName::LayoutTemplate)
            .child(
                Button::new("new-template", tr!("New Template"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(|_, _, cx| run_command(NEW_TEMPLATE, cx)),
            )
            .child(
                Button::new("open-templates", tr!("Open Templates"))
                    .on_click(|_, _, cx| run_command(OPEN_TEMPLATES, cx)),
            );
        div().pb(rems_from_px(20.)).child(summary)
    }
}
