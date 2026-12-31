use std::rc::Rc;

use gpui::{App, ElementId, Hsla, IntoElement, RenderOnce, SharedString, Window};

use crate::popup::{Place, menu_button, owner_bounds};
use crate::{Align, Button, ControlSize, Menu, MenuItem};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A button that shows one of several choices, and a menu with all of them when it is pressed.
#[derive(IntoElement)]
pub struct PopUpButton {
    id: ElementId,
    label: SharedString,
    choices: Rc<[SharedString]>,
    selected: usize,
    size: ControlSize,
    is_disabled: bool,
    text_color: Option<Hsla>,
    on_select: Option<SelectHandler>,
}

impl PopUpButton {
    /// `label` names the choice as a whole to assistive technology.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            choices: choices.into_iter().map(Into::into).collect(),
            selected,
            size: ControlSize::default(),
            is_disabled: false,
            text_color: None,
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

    /// The color of the choice where the button is not on a page of the theme.
    pub fn text_color(mut self, color: Option<Hsla>) -> Self {
        self.text_color = color;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PopUpButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let choice = self.choices.get(self.selected).cloned();
        let trigger = Button::choice(self.id, self.label, choice.unwrap_or_default())
            .size(self.size)
            .disabled(self.is_disabled)
            .text_color(self.text_color);
        let (choices, selected, on_select) = (self.choices, self.selected, self.on_select);
        let build = move |menu: Menu, _: &mut Window, _: &mut App| {
            choices
                .iter()
                .enumerate()
                .fold(menu, |menu, (index, choice)| {
                    let on_select = on_select.clone();
                    let select = move |window: &mut Window, cx: &mut App| {
                        if let Some(on_select) = &on_select {
                            on_select(index, window, cx);
                        }
                    };
                    menu.item(MenuItem::new(choice.clone(), select).checked(index == selected))
                })
        };
        // Under a button at the end of a row, the menu grows towards the middle of the window.
        let bounds = owner_bounds(trigger.id(), window, cx);
        let is_at_end = bounds.center().x > window.viewport_size().width / 2.0;
        let align = if is_at_end { Align::End } else { Align::Start };
        menu_button(trigger, Rc::new(build), Place::Choices, align, window, cx)
    }
}
