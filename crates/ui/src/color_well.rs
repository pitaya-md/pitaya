use std::rc::Rc;

use css::Color;
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::{
    Button, ButtonVariant, ControlSize, Icon, IconName, IconSize, ThemeContext, Tooltip,
    pick_color, rems_from_px,
};

type ChangeHandler = Rc<dyn Fn(Color, &mut App)>;

/// A button that shows a color and lets the person choose another one with [`pick_color`].
#[derive(IntoElement)]
pub struct ColorWell {
    id: ElementId,
    label: SharedString,
    color: Option<Color>,
    face: Option<AnyElement>,
    size: ControlSize,
    is_pressed: Option<bool>,
    is_disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl ColorWell {
    /// Without a color the well shows a palette.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        color: Option<Color>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            color,
            face: None,
            size: ControlSize::default(),
            is_pressed: None,
            is_disabled: false,
            on_change: None,
        }
    }

    /// What to show in place of the color, beside other choices with a look of their own.
    pub fn face(mut self, face: impl IntoElement) -> Self {
        self.face = Some(face.into_any_element());
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn pressed(mut self, is_pressed: bool) -> Self {
        self.is_pressed = Some(is_pressed);
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    /// See [`pick_color`] for when this runs. It can be after the well is gone.
    pub fn on_change(mut self, handler: impl Fn(Color, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ColorWell {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let face = self.face.unwrap_or_else(|| match self.color {
            Some(color) => div()
                .size(rems_from_px(18.))
                .rounded(rems_from_px(5.))
                .border_1()
                .border_color(cx.theme().colors.border_strong)
                .bg(crate::hsla(color))
                .into_any_element(),
            None => Icon::new(IconName::Palette)
                .size(IconSize::Small)
                .into_any_element(),
        });
        let (label, color) = (self.label.clone(), self.color);
        let button = Button::content(self.id, self.label.clone(), face)
            .variant(ButtonVariant::Ghost)
            .size(self.size)
            .disabled(self.is_disabled)
            .tooltip(Tooltip::new(self.label))
            .when_some(self.is_pressed, Button::pressed)
            .when_some(self.on_change, |button, on_change| {
                button.on_click(move |_, window, cx| {
                    let on_change = on_change.clone();
                    let heard = move |color, cx: &mut App| on_change(color, cx);
                    pick_color(label.clone(), color, heard, window, cx);
                })
            });
        // The button is as wide as its place.
        div().flex().flex_none().child(button)
    }
}
