use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::FluentBuilder,
};
use ui::{
    Button, ControlSize, IconName, Label, LabelSize, Switch, ThemeContext, Tone, menu_surface,
    rems_from_px,
};

use super::{GraphTab, Options};

const WIDTH: f32 = 260.;
const WHY_EXISTING_ONLY: &str = "Parts of this vault are closed to you. A link to a file that is \
    not here could show the name of one of them, so those links stay hidden.";

impl GraphTab {
    /// The button over the graph, and the options that it shows.
    pub(super) fn panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = Button::icon_only("graph-options", IconName::Sliders, "Graph Options")
            .discloses(self.has_panel)
            .on_click(cx.listener(|this, _, window, cx| {
                this.has_panel = !this.has_panel;
                if !this.has_panel {
                    this.focus.focus(window, cx);
                }
                cx.notify();
            }));
        let options = self.has_panel.then(|| self.options_list(cx));
        div()
            .absolute()
            .top(rems_from_px(10.))
            .right(rems_from_px(10.))
            .flex()
            .flex_col()
            .items_end()
            .gap(rems_from_px(6.))
            .child(div().occlude().child(button))
            .children(options)
    }

    fn options_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let options = self.options;
        let is_fixed = !self.sees_everything;
        let existing_only = switch(
            "Existing files only",
            options.existing_only || is_fixed,
            is_fixed,
            cx.listener(|this, is_on: &bool, _, cx| {
                let existing_only = *is_on;
                let options = this.options;
                this.set_options(
                    Options {
                        existing_only,
                        ..options
                    },
                    cx,
                );
            }),
        );
        let tags = switch(
            "Tags",
            options.tags,
            false,
            cx.listener(|this, tags: &bool, _, cx| {
                let (tags, options) = (*tags, this.options);
                this.set_options(Options { tags, ..options }, cx);
            }),
        );
        let attachments = switch(
            "Attachments",
            options.attachments,
            false,
            cx.listener(|this, attachments: &bool, _, cx| {
                let (attachments, options) = (*attachments, this.options);
                this.set_options(
                    Options {
                        attachments,
                        ..options
                    },
                    cx,
                );
            }),
        );
        let orphans = switch(
            "Orphans",
            options.orphans,
            false,
            cx.listener(|this, orphans: &bool, _, cx| {
                let (orphans, options) = (*orphans, this.options);
                this.set_options(Options { orphans, ..options }, cx);
            }),
        );
        let problem = self.problem.clone();
        let problem = problem.map(|problem| note(problem, cx.theme().colors.error_text, cx));
        let why =
            is_fixed.then(|| note(WHY_EXISTING_ONLY.into(), cx.theme().colors.text_muted, cx));
        menu_surface(div().id("graph-options-list"), cx)
            .occlude()
            .w(rems_from_px(WIDTH))
            .p(rems_from_px(12.))
            .flex()
            .flex_col()
            .gap(rems_from_px(10.))
            .child(
                Label::new("Filters")
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary),
            )
            .child(self.field.clone())
            .children(problem)
            .child(tags)
            .child(attachments)
            .child(existing_only)
            .children(why)
            .child(orphans)
            .into_any_element()
    }
}

fn switch(
    label: &'static str,
    is_on: bool,
    is_disabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let control = Switch::new(label, label, is_on)
        .size(ControlSize::Small)
        .disabled(is_disabled)
        .hide_label()
        .on_toggle(move |is_on, window, cx| on_toggle(&is_on, window, cx));
    let name = Label::new(label).when(is_disabled, |name| name.tone(Tone::Muted));
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(name)
        .child(control)
}

/// Small text on as many lines as it needs.
fn note(text: SharedString, color: gpui::Hsla, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_size(cx.theme().metrics.font_size - gpui::px(1.))
        .text_color(color)
        .child(text)
}
