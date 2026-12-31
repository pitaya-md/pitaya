use std::rc::Rc;

use gpui::{
    AnimationExt, AnyElement, App, Div, ElementId, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, SharedString, Size, SpringAnimation, SpringConfig,
    Stateful, StatefulInteractiveElement, Styled, Toggled, Window, black, div,
    prelude::FluentBuilder, px, size, white,
};
use theme::Hook;

use crate::control::{Shades, control_focus, focus_ring, pressed};
use crate::{ControlSize, Icon, IconName, Metrics, ThemeContext, rems_from_px};

/// Settles in about 200 ms without overshooting.
const THUMB_SPRING: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// What a switch, a check box and a radio button have in common.
struct Toggle {
    id: ElementId,
    label: SharedString,
    size: ControlSize,
    is_disabled: bool,
    is_label_hidden: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Toggle {
    fn new(id: ElementId, label: SharedString) -> Self {
        Self {
            id,
            label,
            size: ControlSize::default(),
            is_disabled: false,
            is_label_hidden: false,
            on_toggle: None,
        }
    }

    /// A row with the control and its label, all of which toggles the control.
    fn row(
        self,
        role: Role,
        state: Toggled,
        control: Stateful<Div>,
        radius: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let focus = control_focus(&self.id, window, cx);
        let theme = cx.theme();
        let ring = focus_ring(&focus, radius, theme, window);
        let color = if self.is_disabled {
            theme.colors.text_disabled
        } else {
            theme.colors.text
        };
        let row = div()
            .id(self.id)
            .group(GROUP)
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(6.0))
            .text_size(self.size.font_size(theme))
            .text_color(color)
            .whitespace_nowrap()
            .role(role)
            .aria_label(self.label.clone())
            .aria_toggled(state)
            .child(control.relative().flex_none().children(ring))
            .when(!self.is_label_hidden, |row| row.child(self.label));
        if self.is_disabled {
            return row;
        }
        row.track_focus(&focus)
            .when_some(self.on_toggle, |row, on_toggle| {
                row.on_click(move |_, window, cx| on_toggle(state != Toggled::True, window, cx))
            })
    }
}

/// A press anywhere on the row shows on the control.
const GROUP: &str = "toggle";

macro_rules! toggle_options {
    ($toggle:ident) => {
        impl $toggle {
            pub fn size(mut self, size: ControlSize) -> Self {
                self.toggle.size = size;
                self
            }

            pub fn disabled(mut self, is_disabled: bool) -> Self {
                self.toggle.is_disabled = is_disabled;
                self
            }

            /// Leaves the label to assistive technology, for a control next to its own
            /// description.
            pub fn hide_label(mut self) -> Self {
                self.toggle.is_label_hidden = true;
                self
            }
        }
    };
}

/// Turns something on or off at once.
#[derive(IntoElement)]
pub struct Switch {
    toggle: Toggle,
    is_on: bool,
}

toggle_options!(Switch);

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, is_on: bool) -> Self {
        Self {
            toggle: Toggle::new(id.into(), label.into()),
            is_on,
        }
    }

    /// Called with the state that the user asks for.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle.on_toggle = Some(Rc::new(handler));
        self
    }
}

/// The size of a switch, and of its thumb.
fn switch_sizes(size_of_control: ControlSize, metrics: &Metrics) -> (Size<Pixels>, Size<Pixels>) {
    let (area, thumb) = match size_of_control {
        ControlSize::Mini => (size(px(36.0), px(16.0)), size(px(22.0), px(13.0))),
        ControlSize::Small => (size(px(44.0), px(20.0)), size(px(26.0), px(16.0))),
        ControlSize::Regular => (size(px(54.0), px(24.0)), size(px(32.0), px(20.0))),
        ControlSize::Large => (size(px(64.0), px(28.0)), size(px(39.0), px(24.0))),
    };
    let scaled = |size: Size<Pixels>| size.map(|side| metrics.scaled(side));
    (scaled(area), scaled(thumb))
}

/// How much of a control that is off or on is left when it is disabled.
const DISABLED: f32 = 0.5;
const DISABLED_ON: f32 = 0.7;

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let shades = Shades::new(theme, window);
        let (hook, own) = match self.is_on {
            true => (Hook::CheckedSwitch, shades.on(0.14)),
            false => (Hook::Switch, theme.colors.fill_quiet_strong),
        };
        let track = theme.hook(hook).and_then(|hook| hook.background());
        let track = track.unwrap_or(own.into());
        let track = match (self.toggle.is_disabled, self.is_on && shades.is_active()) {
            (false, _) => track,
            (true, true) => track.opacity(DISABLED_ON),
            (true, false) => track.opacity(DISABLED),
        };
        let (area, thumb_area) = switch_sizes(self.toggle.size, &cx.theme().metrics);
        let inset = (area.height - thumb_area.height) / 2.0;
        let travel = area.width - thumb_area.width - inset * 2.0;
        let position = if self.is_on { 1.0 } else { 0.0 };
        let thumb = theme.refine(thumb(thumb_area), Hook::SwitchThumb);
        let thumb = thumb.with_spring(
            "thumb",
            SpringAnimation::new(THUMB_SPRING).to(position),
            move |thumb, position: f32| thumb.ml(inset + travel * position),
        );
        let control = div()
            .id("track")
            .flex()
            .items_center()
            .w(area.width)
            .h(area.height)
            .rounded_full();
        let control = theme.refine(control, hook).bg(track).child(thumb);
        let hover = theme.hook(hook).filter(|_| !self.toggle.is_disabled);
        let control = control.when_some(hover, |control, refinement| {
            // The pointer reaches the group only through elements with a hit area.
            let control = control.cursor_default();
            control.group_hover(GROUP, |_| refinement.hover.clone())
        });
        let radius = area.height / 2.0;
        self.toggle
            .row(Role::Switch, self.is_on.into(), control, radius, window, cx)
    }
}

/// What the user moves in a switch or a slider.
pub(crate) fn thumb(area: Size<Pixels>) -> Div {
    div()
        .w(area.width)
        .h(area.height)
        .rounded_full()
        .bg(white())
        .shadow(vec![
            gpui::BoxShadow::new(px(0.0), px(0.5), black().opacity(0.1)).blur_radius(px(3.0)),
        ])
}

/// Selects one of several things, or shows that only some of a group are selected.
#[derive(IntoElement)]
pub struct Checkbox {
    toggle: Toggle,
    state: Toggled,
    is_round: bool,
}

toggle_options!(Checkbox);

impl Checkbox {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        state: impl Into<Toggled>,
    ) -> Self {
        Self {
            toggle: Toggle::new(id.into(), label.into()),
            state: state.into(),
            is_round: false,
        }
    }

    /// Makes the box a circle, which only tasks have. Elsewhere it would look like a radio button.
    pub fn round(mut self) -> Self {
        self.is_round = true;
        self
    }

    /// Called with the state that the user asks for. A mixed checkbox asks to be checked.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle.on_toggle = Some(Rc::new(handler));
        self
    }
}

/// Picks one of a few choices that are all in view.
#[derive(IntoElement)]
pub struct RadioButton {
    toggle: Toggle,
    is_selected: bool,
}

toggle_options!(RadioButton);

impl RadioButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        is_selected: bool,
    ) -> Self {
        Self {
            toggle: Toggle::new(id.into(), label.into()),
            is_selected,
        }
    }

    /// Called when the user picks this choice.
    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.toggle.on_toggle = Some(Rc::new(move |_, window, cx| handler(window, cx)));
        self
    }
}

fn box_size(size: ControlSize, metrics: &Metrics) -> Pixels {
    metrics.scaled(match size {
        ControlSize::Mini => px(12.0),
        ControlSize::Small => px(14.0),
        ControlSize::Regular => px(16.0),
        ControlSize::Large => px(18.0),
    })
}

/// The box or circle that holds the mark of a check box or radio button.
fn mark_box(
    toggle: &Toggle,
    radius: Pixels,
    mark: Option<impl FnOnce(Hsla) -> AnyElement>,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let shades = Shades::new(theme, window);
    let is_on = mark.is_some();
    let (fill, color) = match (toggle.is_disabled, is_on) {
        (true, _) => (
            theme.colors.fill_quiet_strong.opacity(DISABLED),
            theme.colors.text_disabled,
        ),
        (false, true) => (shades.on(0.14), shades.mark()),
        (false, false) => (gpui::transparent_black(), theme.colors.text),
    };
    let when_pressed = pressed(fill, theme);
    div()
        .id("mark")
        .flex()
        .items_center()
        .justify_center()
        .size(box_size(toggle.size, &theme.metrics))
        .rounded(radius)
        .bg(fill)
        .when(!is_on, |mark_box| {
            mark_box
                .border(px(1.5))
                .border_color(theme.colors.text_placeholder)
        })
        // A press on the group only reaches elements with a hit area, which a cursor gives.
        .cursor_default()
        .when(!toggle.is_disabled, |mark_box| {
            mark_box.group_active(GROUP, |style| style.bg(when_pressed))
        })
        .children(mark.map(|mark| mark(color)))
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let side = box_size(self.toggle.size, &cx.theme().metrics);
        let radius = if self.is_round {
            side / 2.0
        } else {
            side * 0.28
        };
        let state = self.state;
        let mark = (state != Toggled::False).then_some(move |color| {
            if state == Toggled::Mixed {
                let dash = div().w(side * 0.4).h(side * 0.125);
                return dash.rounded_full().bg(color).into_any_element();
            }
            Icon::new(IconName::Check)
                .size(side * 0.8)
                .color(color)
                .into_any_element()
        });
        let control = mark_box(&self.toggle, radius, mark, window, cx);
        self.toggle
            .row(Role::CheckBox, self.state, control, radius, window, cx)
    }
}

impl RenderOnce for RadioButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let side = box_size(self.toggle.size, &cx.theme().metrics);
        let mark = self.is_selected.then_some(move |color| {
            let dot = div().size(side * 0.32).rounded_full().bg(color);
            dot.into_any_element()
        });
        let radius = side / 2.0;
        let control = mark_box(&self.toggle, radius, mark, window, cx);
        let state = self.is_selected.into();
        self.toggle
            .row(Role::RadioButton, state, control, radius, window, cx)
    }
}
