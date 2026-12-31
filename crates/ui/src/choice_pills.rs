use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Rems, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::control::{control_focus, focus_ring, over, pressed};
use crate::{ActiveTheme, IconSize, rems_from_px};
use crate::{ControlSize, Icon, IconName, SelectNext, SelectPrevious, ThemeContext, actions};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One of the choices of [`ChoicePills`].
pub struct ChoicePill {
    label: SharedString,
    icon: Option<IconName>,
}

impl ChoicePill {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Choices that wrap over as many lines as they need, at most one of which is selected. The arrow
/// keys move the selection.
#[derive(IntoElement)]
pub struct ChoicePills {
    id: ElementId,
    label: SharedString,
    pills: Vec<ChoicePill>,
    selected: Option<usize>,
    is_compact: bool,
    on_select: Option<SelectHandler>,
}

impl ChoicePills {
    /// `label` names the choice as a whole to assistive technology.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        pills: impl IntoIterator<Item = ChoicePill>,
        selected: Option<usize>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            pills: pills.into_iter().collect(),
            selected,
            is_compact: false,
            on_select: None,
        }
    }

    /// Less space in and between the pills, for a narrow column.
    pub fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

fn pill(
    index: usize,
    ChoicePill { label, icon }: ChoicePill,
    is_selected: bool,
    padding: Rems,
    on_select: Option<SelectHandler>,
    theme: &ActiveTheme,
) -> impl IntoElement + use<> {
    let colors = &theme.colors;
    let size = ControlSize::Small;
    let (fill, text) = match is_selected {
        true => (colors.text, colors.background),
        false => (colors.surface_raised, colors.text),
    };
    let hover = match is_selected {
        true => fill,
        false => over(fill, colors.fill_quiet),
    };
    let active = pressed(fill, theme);
    div()
        .id(index)
        .debug_selector(|| format!("choice-{label}"))
        .flex()
        .flex_none()
        .items_center()
        .gap(rems_from_px(6.0))
        .h(size.height(theme))
        .px(padding)
        .rounded(size.radius(theme))
        .bg(fill)
        .text_color(text)
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_toggled(is_selected.into())
        .when(!is_selected, |pill| {
            pill.shadow(theme.elevations.raised.clone())
        })
        .when_some(on_select, |pill, on_select| {
            pill.hover(move |style| style.bg(hover))
                .active(move |style| style.bg(active))
                .on_click(move |_, window, cx| on_select(index, window, cx))
        })
        .children(icon.map(|icon| Icon::new(icon).size(IconSize::Small)))
        .child(label)
}

impl RenderOnce for ChoicePills {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, window, cx);
        let theme = cx.theme();
        let (count, selected) = (self.pills.len(), self.selected);
        let radius = ControlSize::Small.radius(theme);
        let on_select = self.on_select;
        let (padding, gap) = match self.is_compact {
            true => (rems_from_px(8.0), rems_from_px(4.0)),
            false => (rems_from_px(10.0), rems_from_px(6.0)),
        };
        let pills = self.pills.into_iter().enumerate().map(|(index, shown)| {
            let is_selected = selected == Some(index);
            let ring = (is_selected || (selected.is_none() && index == 0))
                .then(|| focus_ring(&focus, radius, theme, window));
            div()
                .relative()
                .flex_none()
                .child(pill(
                    index,
                    shown,
                    is_selected,
                    padding,
                    on_select.clone(),
                    theme,
                ))
                .children(ring.flatten())
        });
        let pills: Vec<_> = pills.collect();
        let control = div()
            .id(self.id)
            .key_context(actions::SEGMENTED_CONTROL)
            .flex()
            .flex_wrap()
            .gap(gap)
            .text_size(ControlSize::Small.font_size(theme))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .role(Role::RadioGroup)
            .aria_label(self.label)
            .children(pills);
        let Some(on_select) = on_select else {
            return control;
        };
        control
            .track_focus(&focus)
            .on_action({
                let on_select = on_select.clone();
                move |_: &SelectNext, window, cx| {
                    let next = selected.map_or(0, |selected| selected + 1);
                    if next < count {
                        on_select(next, window, cx);
                    }
                }
            })
            .on_action(move |_: &SelectPrevious, window, cx| {
                if let Some(previous) = selected.and_then(|selected| selected.checked_sub(1)) {
                    on_select(previous, window, cx);
                }
            })
    }
}
