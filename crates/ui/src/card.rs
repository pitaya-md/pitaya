use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    div, px,
};
use smallvec::SmallVec;

use crate::active_theme::StylesContext;
use crate::control::outline;
use crate::{ActiveTheme, ControlStyle, ThemeContext};

const SELECTED_LINE: Pixels = px(2.0);

pub(crate) struct Styles(ControlStyle);

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let style = StyleRefinement::default;
        let card = style()
            .rounded(theme.metrics.radius)
            .border_1()
            .border_color(colors.border_subtle)
            .bg(colors.background_elevated)
            .text_color(colors.text);
        let card = ControlStyle::new(card)
            .hover(style().border_color(colors.border))
            .active(style().border_color(colors.border_strong));
        Self(card.focus_ring(theme))
    }
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A raised surface as wide as its place that opens something, such as a note on a board. The label
/// names it for assistive technology.
#[derive(IntoElement)]
pub struct Card {
    id: ElementId,
    label: SharedString,
    children: SmallVec<[AnyElement; 2]>,
    is_selected: bool,
    on_click: Option<ClickHandler>,
}

impl Card {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            children: SmallVec::new(),
            is_selected: false,
            on_click: None,
        }
    }

    /// Outlines the card of what shows beside it.
    pub fn selected(mut self, is_selected: bool) -> Self {
        self.is_selected = is_selected;
        self
    }

    /// Without it the card only shows something and never has the focus.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = &cx.styles().card.0;
        let theme = cx.theme();
        let line = self
            .is_selected
            .then(|| outline(SELECTED_LINE, theme.metrics.radius, theme.colors.accent));
        let card = div()
            .id(self.id)
            .flex()
            .flex_col()
            .relative()
            .w_full()
            .aria_label(self.label)
            .children(self.children)
            .children(line);
        match self.on_click {
            Some(on_click) => style
                .apply(card, window)
                .role(Role::Button)
                .focusable()
                .tab_stop(true)
                .on_click(move |event, window, cx| on_click(event, window, cx))
                .into_any_element(),
            None => style.apply_rest(card).role(Role::Group).into_any_element(),
        }
    }
}
