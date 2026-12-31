use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Rems, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::control::{control_focus, focus_ring, pressed};
use crate::{ControlSize, SelectNext, SelectPrevious, ThemeContext, actions, rems_from_px};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A few choices side by side, one of which is selected. The arrow keys move the selection.
#[derive(IntoElement)]
pub struct SegmentedControl {
    id: ElementId,
    label: SharedString,
    segments: Vec<SharedString>,
    selected: usize,
    size: ControlSize,
    is_disabled: bool,
    on_select: Option<SelectHandler>,
}

impl SegmentedControl {
    /// `label` names the choice as a whole to assistive technology.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        segments: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            segments: segments.into_iter().map(Into::into).collect(),
            selected,
            size: ControlSize::default(),
            is_disabled: false,
            on_select: None,
        }
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

const DISABLED: f32 = 0.5;

fn padding(size: ControlSize) -> Rems {
    match size {
        ControlSize::Mini => rems_from_px(10.0),
        ControlSize::Small => rems_from_px(12.0),
        ControlSize::Regular => rems_from_px(14.0),
        ControlSize::Large => rems_from_px(20.0),
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, window, cx);
        let theme = cx.theme();
        let radius = self.size.radius(theme);
        let (count, selected) = (self.segments.len(), self.selected);
        let colors = &theme.colors;
        let (fill, selected_fill) = (colors.fill_quiet, colors.surface_raised);
        let (fill, text, selected_text) = if self.is_disabled {
            let text = colors.text_disabled;
            (fill.opacity(DISABLED), text, text)
        } else {
            (fill, colors.text_secondary, colors.text)
        };
        let on_select = self.on_select.filter(|_| !self.is_disabled);
        let segments = self.segments.into_iter().enumerate().map(|(index, label)| {
            let is_selected = index == selected;
            div()
                .id(index)
                .flex()
                .items_center()
                .h_full()
                .px(padding(self.size))
                .rounded(radius)
                .role(Role::RadioButton)
                .aria_label(label.clone())
                .aria_toggled(is_selected.into())
                .when(is_selected, |segment| {
                    segment
                        .bg(selected_fill)
                        .shadow(theme.elevations.raised.clone())
                        .text_color(selected_text)
                })
                .when_some(on_select.clone(), |segment, on_select| {
                    let base = if is_selected {
                        selected_fill
                    } else {
                        fill.opacity(0.0)
                    };
                    let fill = pressed(base, theme);
                    segment
                        .active(move |style| style.bg(fill))
                        .on_click(move |_, window, cx| on_select(index, window, cx))
                })
                .child(label)
        });
        let control = div()
            .id(self.id)
            .key_context(actions::SEGMENTED_CONTROL)
            .relative()
            .flex()
            .flex_none()
            .h(self.size.height(theme))
            .rounded(radius)
            .bg(fill)
            .text_size(self.size.font_size(theme))
            .text_color(text)
            .whitespace_nowrap()
            .role(Role::RadioGroup)
            .aria_label(self.label)
            .children(segments);
        let Some(on_select) = on_select else {
            return control;
        };
        control
            .track_focus(&focus)
            .children(focus_ring(&focus, radius, theme, window))
            .on_action({
                let on_select = on_select.clone();
                move |_: &SelectNext, window, cx| {
                    if selected + 1 < count {
                        on_select(selected + 1, window, cx);
                    }
                }
            })
            .on_action(move |_: &SelectPrevious, window, cx| {
                if let Some(previous) = selected.checked_sub(1) {
                    on_select(previous, window, cx);
                }
            })
    }
}
