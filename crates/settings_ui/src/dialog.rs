//! What the dialogs and pages of features share.

use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative,
};
use language::tr;
use ui::{Button, Icon, IconName, Label, LabelSize, ThemeContext, Tone, rems_from_px};

type Press = Box<dyn Fn(&mut Window, &mut App)>;
type Toggle = Rc<dyn Fn(&mut Window, &mut App)>;

/// Around the text of a button, so that the text of a [`Disclosure`] starts at the edge.
const TOGGLE_PADDING: Pixels = px(14.);

/// The first line of a dialog: what it is for, and the way out.
#[derive(IntoElement)]
pub struct DialogHeader {
    title: SharedString,
    detail: Option<SharedString>,
    actions: Vec<AnyElement>,
    on_close: Press,
}

impl DialogHeader {
    pub fn new(
        title: impl Into<SharedString>,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            detail: None,
            actions: Vec::new(),
            on_close: Box::new(on_close),
        }
    }

    /// A second line, such as the name of the note that the dialog is about.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl ParentElement for DialogHeader {
    /// Puts buttons before the one that closes the dialog.
    fn extend(&mut self, actions: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(actions);
    }
}

impl RenderOnce for DialogHeader {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let on_close = self.on_close;
        let close = Button::icon_only("dialog-close", IconName::Close, tr!("Close"))
            .on_click(move |_, window, cx| on_close(window, cx));
        div()
            .flex()
            .flex_none()
            .w_full()
            .items_center()
            .gap(rems_from_px(8.))
            .child(
                div()
                    .id("dialog-title")
                    .flex_1()
                    .min_w_0()
                    .role(Role::Heading)
                    .child(
                        div()
                            .text_size(rems_from_px(16.))
                            .line_height(relative(1.3))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title),
                    )
                    .children(self.detail.map(|detail| {
                        Label::new(detail)
                            .size(LabelSize::Small)
                            .tone(Tone::Secondary)
                    })),
            )
            .children(self.actions)
            .child(close)
    }
}

/// A line that shows and hides what most people do not need.
#[derive(IntoElement)]
pub struct Disclosure {
    id: SharedString,
    label: SharedString,
    is_open: bool,
    on_toggle: Toggle,
    children: Vec<AnyElement>,
}

impl Disclosure {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        is_open: bool,
        on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            is_open,
            on_toggle: Rc::new(on_toggle),
            children: Vec::new(),
        }
    }
}

impl ParentElement for Disclosure {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}

impl RenderOnce for Disclosure {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let chevron = match self.is_open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let face = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .py(rems_from_px(6.))
            .child(Label::new(self.label.clone()).tone(Tone::Secondary))
            .child(Icon::new(chevron).color(colors.text_muted));
        let on_toggle = self.on_toggle;
        let toggle = Button::content(self.id, self.label, face)
            .discloses(self.is_open)
            .on_click(move |_, window, cx| on_toggle(window, cx));
        div()
            .w_full()
            .border_t_1()
            .border_color(colors.border)
            .pt(rems_from_px(4.))
            .child(
                div()
                    .mx(-cx.theme().metrics.scaled(TOGGLE_PADDING))
                    .child(toggle),
            )
            .children(self.is_open.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(12.))
                    .pt(rems_from_px(8.))
                    .children(self.children)
            }))
    }
}
