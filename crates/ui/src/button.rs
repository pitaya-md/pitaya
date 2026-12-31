use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Rems, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, Toggled, Window, div,
    prelude::FluentBuilder, px,
};
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::control::{control_focus, focus_ring, over, pressed};
use crate::control_style::edge;
use crate::{
    ActiveTheme, ControlSize, ControlStyle, Icon, IconName, IconSize, Metrics, ThemeContext,
    Tooltip, rems_from_px,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// The primary action. A view has at most one.
    #[default]
    Default,
    Secondary,
    Outline,
    Ghost,
    Destructive,
    /// A ghost button in the status bar.
    StatusItem,
}

pub(crate) struct Styles {
    text: VariantStyles,
    icon: VariantStyles,
    /// The button of a menu with choices, such as the one that chooses the theme.
    choice: ControlStyle,
}

struct VariantStyles {
    default: ControlStyle,
    /// The default button in a window that is not active.
    inactive: ControlStyle,
    secondary: ControlStyle,
    outline: ControlStyle,
    ghost: ControlStyle,
    destructive: ControlStyle,
    status_item: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        Self {
            text: VariantStyles::new(theme, |style, hook| style.hook(hook, theme)),
            // One of them leads to the settings.
            icon: VariantStyles::new(theme, |style, hook| {
                style
                    .hook_within_reach(hook, theme)
                    .hook(Hook::IconButton, theme)
            }),
            choice: field(theme).hook_within_reach(Hook::SecondaryButton, theme),
        }
    }
}

fn filled(fill: Hsla, text: Hsla, theme: &ActiveTheme) -> ControlStyle {
    let style = StyleRefinement::default;
    ControlStyle::new(style().bg(fill).text_color(text)).active(style().bg(pressed(fill, theme)))
}

/// A button that holds a value, on the same surface as a field for text.
fn field(theme: &ActiveTheme) -> ControlStyle {
    let colors = &theme.colors;
    let rest = StyleRefinement::default()
        .bg(colors.input)
        .text_color(colors.text)
        .shadow(vec![edge(colors.input_border)]);
    let hover = StyleRefinement::default().bg(over(colors.input, colors.fill_quiet));
    let active = StyleRefinement::default().bg(pressed(colors.input, theme));
    ControlStyle::new(rest).hover(hover).active(active)
}

fn raised(theme: &ActiveTheme) -> ControlStyle {
    let colors = &theme.colors;
    let hover = StyleRefinement::default().bg(colors.surface_raised_hover);
    let rest = StyleRefinement::default()
        .bg(colors.surface_raised)
        .text_color(colors.text)
        .shadow(theme.elevations.raised.clone());
    let active = StyleRefinement::default().bg(pressed(colors.surface_raised, theme));
    ControlStyle::new(rest).hover(hover).active(active)
}

impl VariantStyles {
    /// `themed` puts what the theme sets on a hook over a style.
    fn new(theme: &ActiveTheme, themed: impl Fn(ControlStyle, Hook) -> ControlStyle) -> Self {
        let colors = &theme.colors;
        let style = StyleRefinement::default;
        let quiet = ControlStyle::new(style().text_color(colors.text_secondary))
            .hover(style().bg(colors.fill_quiet).text_color(colors.text))
            .active(style().bg(colors.fill_quiet_strong).text_color(colors.text));
        let status_item = ControlStyle::new(style().text_color(colors.text_muted))
            .hover(style().bg(colors.fill_quiet).text_color(colors.text))
            .active(style().bg(colors.fill_quiet_strong).text_color(colors.text));
        let secondary = themed(raised(theme), Hook::SecondaryButton);
        let default = filled(colors.button_primary, colors.button_primary_text, theme)
            .hover(style().bg(colors.button_primary_hover));
        let default = themed(default, Hook::DefaultButton);
        let inactive = match theme.hook(Hook::DefaultButton) {
            Some(_) => default.clone(),
            None => secondary.clone(),
        };
        let outline = ControlStyle::new(
            style()
                .border_1()
                .border_color(colors.border_strong)
                .text_color(colors.text),
        )
        .hover(style().bg(colors.fill_quiet))
        .active(style().bg(colors.fill_quiet_strong));
        let destructive = filled(colors.surface_raised, colors.error_text, theme);
        Self {
            default,
            inactive,
            secondary,
            outline: themed(outline, Hook::OutlineButton),
            status_item: themed(status_item, Hook::StatusbarItem),
            ghost: themed(quiet, Hook::GhostButton),
            destructive: themed(destructive, Hook::DestructiveButton),
        }
    }

    fn get(&self, variant: ButtonVariant, is_window_active: bool) -> &ControlStyle {
        match variant {
            ButtonVariant::Default if !is_window_active => &self.inactive,
            ButtonVariant::Default => &self.default,
            ButtonVariant::Secondary => &self.secondary,
            ButtonVariant::Outline => &self.outline,
            ButtonVariant::Ghost => &self.ghost,
            ButtonVariant::Destructive => &self.destructive,
            ButtonVariant::StatusItem => &self.status_item,
        }
    }
}

struct Dimensions {
    padding: Pixels,
    icon: IconSize,
}

impl Dimensions {
    fn new(size: ControlSize, metrics: &Metrics) -> Self {
        let (padding, icon) = match size {
            ControlSize::Mini => (10.0, IconSize::XSmall),
            ControlSize::Small => (12.0, IconSize::Small),
            ControlSize::Regular => (14.0, IconSize::Small),
            ControlSize::Large => (20.0, IconSize::Large),
        };
        Self {
            padding: metrics.scaled(px(padding)),
            icon,
        }
    }
}

/// What a button [in a cell](Button::in_cell) has beside its text.
pub const CELL_PADDING: Rems = rems_from_px(8.0);

const STATUS_ITEM_PADDING: Rems = rems_from_px(6.0);

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type PressHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a button shows. An icon alone still has a label, for assistive technology and the tooltip.
enum Face {
    Text(Option<IconName>),
    Icon(IconName),
    /// One of several choices, which the label names as a whole.
    Choice(SharedString),
    Content(AnyElement),
}

/// The side of a button that another one stands against.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joint {
    Left,
    Right,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    face: Face,
    variant: ButtonVariant,
    size: ControlSize,
    is_disabled: bool,
    text_color: Option<Hsla>,
    is_pressed: Option<bool>,
    is_expanded: Option<bool>,
    discloses: Option<bool>,
    pulls_down: bool,
    is_in_cell: bool,
    joint: Option<Joint>,
    tooltip: Option<Tooltip>,
    on_press: Option<PressHandler>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            face: Face::Text(None),
            variant: ButtonVariant::default(),
            size: ControlSize::default(),
            is_disabled: false,
            text_color: None,
            is_pressed: None,
            is_expanded: None,
            discloses: None,
            pulls_down: false,
            is_in_cell: false,
            joint: None,
            tooltip: None,
            on_press: None,
            on_click: None,
        }
    }

    /// A square button that shows only an icon, and its label in a tooltip.
    pub fn icon_only(
        id: impl Into<ElementId>,
        icon: IconName,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        Self {
            face: Face::Icon(icon),
            variant: ButtonVariant::Ghost,
            tooltip: Some(Tooltip::new(label.clone())),
            ..Self::new(id, label)
        }
    }

    /// A button as wide as its place that shows an element, such as the value in a cell of a table.
    /// The label names it for assistive technology.
    pub fn content(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            face: Face::Content(content.into_any_element()),
            variant: ButtonVariant::Ghost,
            ..Self::new(id, label)
        }
    }

    /// The button of a menu with choices, which shows the one that is selected.
    pub(crate) fn choice(id: ElementId, label: SharedString, choice: SharedString) -> Self {
        Self {
            face: Face::Choice(choice),
            variant: ButtonVariant::Secondary,
            ..Self::new(id, label)
        }
    }

    /// A button in the status bar, as small as the texts beside it, so that the bar does not grow.
    pub fn status_item(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            variant: ButtonVariant::StatusItem,
            size: ControlSize::Mini,
            ..Self::new(id, label)
        }
    }

    /// Gives the button the look of a cell in a table or in a list of properties: the corners of a
    /// row, and only [`CELL_PADDING`] beside what it shows.
    pub fn in_cell(mut self) -> Self {
        self.is_in_cell = true;
        self
    }

    pub(crate) fn id(&self) -> &ElementId {
        &self.id
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.face = match self.face {
            Face::Text(_) => Face::Text(Some(icon)),
            Face::Icon(_) => Face::Icon(icon),
            face @ (Face::Choice(_) | Face::Content(_)) => face,
        };
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub(crate) fn text_color(mut self, color: Option<Hsla>) -> Self {
        self.text_color = color;
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    /// Makes this a button that stays pressed, such as one that shows a panel.
    pub fn pressed(mut self, is_pressed: bool) -> Self {
        self.is_pressed = Some(is_pressed);
        self
    }

    /// Says whether the popup that this button opens is open.
    pub(crate) fn expanded(mut self, is_expanded: bool) -> Self {
        self.is_expanded = Some(is_expanded);
        self
    }

    /// Says whether what the button shows and hides below it is there.
    pub fn discloses(mut self, is_shown: bool) -> Self {
        self.discloses = Some(is_shown);
        self
    }

    /// Shows that the button opens a menu of commands.
    pub(crate) fn pulls_down(mut self) -> Self {
        self.pulls_down = true;
        self
    }

    /// Makes this the first of two buttons that look like one.
    pub fn joined_right(mut self) -> Self {
        self.joint = Some(Joint::Right);
        self
    }

    /// Makes this the second of two buttons that look like one.
    pub fn joined_left(mut self) -> Self {
        self.joint = Some(Joint::Left);
        self
    }

    pub fn tooltip(mut self, tooltip: Tooltip) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// Called as the mouse goes down, for what opens under the pressed button.
    pub(crate) fn on_press(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Runs `action` where the focus is, and shows its keys in the tooltip.
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        let tooltip = self.tooltip.take();
        let tooltip = tooltip.unwrap_or_else(|| Tooltip::new(self.label.clone()));
        self.tooltip(tooltip.action(action.boxed_clone()))
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
    }
}

/// How much of a button's fill is left when it is disabled.
const DISABLED: f32 = 0.5;

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, window, cx);
        let was_pressed = window.use_keyed_state((self.id.clone(), "pressed"), cx, |_, _| false);
        let styles = cx.styles();
        let style = match self.face {
            Face::Choice(_) => &styles.buttons.choice,
            Face::Icon(_) => {
                let is_active = window.is_window_active();
                styles.buttons.icon.get(self.variant, is_active)
            }
            _ => {
                let is_active = window.is_window_active();
                styles.buttons.text.get(self.variant, is_active)
            }
        };
        let theme = cx.theme();
        let dimensions = Dimensions::new(self.size, &theme.metrics);
        let height = self.size.height(theme);
        let is_status_item = self.variant == ButtonVariant::StatusItem;
        let radius = match self.face {
            Face::Choice(_) => (theme.metrics.radius - px(2.0)).min(self.size.radius(theme)),
            _ if self.is_in_cell || is_status_item => {
                theme.metrics.row_radius.min(self.size.radius(theme))
            }
            _ => self.size.radius(theme),
        };
        let is_held = self.is_pressed == Some(true) || self.is_expanded == Some(true);

        let button = div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(rems_from_px(5.0))
            .h(height)
            .rounded(radius)
            .text_size(self.size.font_size(theme))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .role(Role::Button)
            .aria_label(self.label.clone())
            .when_some(
                self.is_expanded.or(self.discloses),
                |button, is_expanded| button.aria_expanded(is_expanded),
            )
            .when_some(self.is_pressed, |button, is_pressed| {
                button.aria_toggled(Toggled::from(is_pressed))
            });
        let is_choice = matches!(self.face, Face::Choice(_));
        let menu_mark = match &self.face {
            Face::Choice(_) => Some(IconName::ChevronDown),
            Face::Text(_) if self.pulls_down && !is_status_item => Some(IconName::ChevronDown),
            Face::Text(_) | Face::Icon(_) | Face::Content(_) => None,
        };
        let button = match self.face {
            Face::Choice(choice) => button
                .px(dimensions.padding)
                .font_weight(FontWeight::NORMAL)
                .role(Role::ComboBox)
                .aria_value(choice.clone())
                .child(choice),
            Face::Text(icon) => button
                .px(dimensions.padding)
                .when_some(icon, |button, icon| {
                    button.child(Icon::new(icon).size(dimensions.icon))
                })
                .child(self.label),
            Face::Icon(icon) => button
                .w(height)
                .child(Icon::new(icon).size(dimensions.icon)),
            Face::Content(content) => button
                .w_full()
                .h_auto()
                .min_h(height)
                .px(dimensions.padding)
                .justify_start()
                .child(content),
        };
        let button = button.when(self.is_in_cell, |button| {
            button.px(CELL_PADDING).font_weight(FontWeight::NORMAL)
        });
        let button = button.when(is_status_item, |button| {
            button
                .h_auto()
                .px(STATUS_ITEM_PADDING)
                .font_weight(FontWeight::NORMAL)
        });
        let button = button.when_some(menu_mark, |button, mark| {
            let icon = Icon::new(mark).size(IconSize::XSmall);
            let icon = icon.when(is_choice, |icon| icon.color(theme.colors.text_muted));
            button
                .justify_between()
                .pr(dimensions.padding - theme.metrics.scaled(px(4.0)))
                .child(div().pl(dimensions.padding).child(icon))
        });
        let button = if self.is_disabled {
            let fill = style.rest().background.clone();
            let fill = fill.and_then(|fill| fill.color());
            style
                .apply_rest(button)
                .when_some(fill, |button, fill| button.bg(fill.opacity(DISABLED)))
                .text_color(theme.colors.text_disabled)
        } else {
            style
                .apply(button, window)
                .when_some(self.text_color, |button, color| button.text_color(color))
                .track_focus(&focus)
                .children(focus_ring(&focus, radius, theme, window))
                .when(is_held, |button| {
                    let fill = pressed(theme.colors.surface_raised, theme);
                    button.bg(fill).text_color(theme.colors.text)
                })
                .when_some(self.on_press, |button, on_press| {
                    button.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        on_press(window, cx);
                    })
                })
                .when_some(self.on_click, |button, on_click| {
                    button.on_click(move |event, window, cx| on_click(event, window, cx))
                })
        };
        let button = match self.joint {
            Some(Joint::Left) => button.rounded_l(px(0.0)),
            Some(Joint::Right) => button.rounded_r(px(0.0)),
            None => button,
        };
        let covers_popup = self.is_expanded == Some(true);
        let Some(tooltip) = self.tooltip.filter(|_| !covers_popup) else {
            return button;
        };
        // What a press opens can cover the button while the mouse still rests on it.
        let (pressed, left) = (was_pressed.clone(), was_pressed.clone());
        button
            .capture_any_mouse_down(move |_, _, cx| {
                pressed.update(cx, |was_pressed, cx| {
                    *was_pressed = true;
                    cx.notify();
                });
            })
            .on_hover(move |is_hovered, _, cx| {
                if !is_hovered {
                    left.update(cx, |was_pressed, cx| {
                        *was_pressed = false;
                        cx.notify();
                    });
                }
            })
            .when(!*was_pressed.read(cx), |button| {
                button.tooltip(tooltip.build())
            })
    }
}
