use std::rc::Rc;

use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, Global, InteractiveElement, IntoElement, KeyBinding, ParentElement, Rems, Render,
    ScrollStrategy, SharedString, Styled, Subscription, UniformListScrollHandle, Window, div,
    prelude::FluentBuilder, uniform_list,
};
use language::tr;
use ui::{
    ControlSize, Icon, IconName, IconSize, Label, LabelSize, ListRow, SelectNext, SelectPrevious,
    TextField, TextFieldEvent, ThemeContext, Tone, rems_from_px,
};

use crate::look::Chip;

const CONTEXT: &str = "ChoiceList";
const IN_FIELD: Option<&str> = Some("ChoiceList > Editor");
const WIDTH: f32 = 228.;
/// Lines texts up with those of the rows.
const ROW_PADDING: Rems = rems_from_px(10.);
/// The half row shows that there are more.
const MOST_ROWS: f32 = 7.5;

#[derive(Default)]
struct HasKeys(bool);

impl Global for HasKeys {}

pub(crate) fn bind_keys(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<HasKeys>().0, true) {
        return;
    }
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, IN_FIELD),
        KeyBinding::new("down", SelectNext, IN_FIELD),
    ]);
}

/// A row of a [`ChoiceList`].
pub struct Choice<K> {
    pub key: K,
    pub label: SharedString,
    pub icon: Option<IconName>,
    /// Shows the label as a chip.
    pub chip: Option<Chip>,
    pub detail: SharedString,
    pub is_on: bool,
}

impl<K> Choice<K> {
    pub fn new(key: K, label: impl Into<SharedString>) -> Self {
        Self {
            key,
            label: label.into(),
            icon: None,
            chip: None,
            detail: SharedString::default(),
            is_on: false,
        }
    }
}

type Find<K> = Rc<dyn Fn(&str, &App) -> Vec<Choice<K>>>;
type Choose<K> = Rc<dyn Fn(&K, &mut Window, &mut App)>;

/// A field over the choices that match its text, for a [`ui::Popover`].
pub struct ChoiceList<K: 'static> {
    title: Option<SharedString>,
    field: Entity<TextField>,
    find: Find<K>,
    choose: Choose<K>,
    empty_text: SharedString,
    stays_open: bool,
    choices: Rc<Vec<Choice<K>>>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _field_events: Subscription,
}

impl<K: 'static> EventEmitter<DismissEvent> for ChoiceList<K> {}

impl<K: 'static> ChoiceList<K> {
    /// `find` gets the text of the field without blanks around it. It runs each time the list is
    /// drawn, so that the rows follow what a choice changes.
    pub fn new(
        placeholder: impl Into<SharedString>,
        find: impl Fn(&str, &App) -> Vec<Choice<K>> + 'static,
        choose: impl Fn(&K, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = placeholder.into();
        let field = cx.new(|cx| {
            TextField::new(placeholder.clone(), window, cx)
                .placeholder(placeholder.clone())
                .size(ControlSize::Small)
        });
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Changed => this.select(0, cx),
            TextFieldEvent::Submitted => this.choose(this.selected, window, cx),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        Self {
            title: None,
            field,
            find: Rc::new(find),
            choose: Rc::new(choose),
            empty_text: tr!("Nothing found").into(),
            stays_open: false,
            choices: Rc::default(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _field_events: events,
        }
    }

    /// Says above the field what the choices are for.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = text.into();
        self
    }

    /// Lets the user choose several, one after the other.
    pub fn stays_open(mut self, stays_open: bool) -> Self {
        self.stays_open = stays_open;
        self
    }

    fn found(&self, cx: &App) -> Vec<Choice<K>> {
        (self.find)(self.field.read(cx).text(cx).trim(), cx)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(count) = isize::try_from(self.choices.len())
            .ok()
            .filter(|len| *len > 0)
        {
            let next = (self.selected.cast_signed() + step).rem_euclid(count);
            self.select(next.cast_unsigned(), cx);
        }
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.found(cx);
        let Some(chosen) = found.into_iter().nth(index) else {
            return;
        };
        if self.stays_open {
            self.field.update(cx, |field, cx| field.set_text("", cx));
        } else {
            cx.emit(DismissEvent);
        }
        let choose = self.choose.clone();
        window.defer(cx, move |window, cx| choose(&chosen.key, window, cx));
    }

    fn row(choice: &Choice<K>, index: usize, is_selected: bool, cx: &App) -> ListRow {
        let accent = cx.theme().colors.accent;
        let end = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .when(!choice.detail.is_empty(), |end| {
                let detail = Label::new(choice.detail.clone());
                end.child(detail.size(LabelSize::Small).tone(Tone::Muted))
            })
            .when(choice.is_on, |end| {
                end.child(
                    Icon::new(IconName::Check)
                        .size(IconSize::XSmall)
                        .color(accent),
                )
            });
        let row = ListRow::new(index, choice.label.clone())
            .selected(is_selected)
            .end(end);
        let row = match choice.icon {
            Some(icon) => row.icon(icon),
            None => row,
        };
        match choice.chip.clone() {
            Some(chip) => row.face(chip),
            None => row,
        }
    }

    fn rows(&self, cx: &Context<Self>) -> impl IntoElement + use<K> {
        let row_height = ListRow::height(false, cx);
        // The size that the list finds by itself makes the popup as high as all the rows.
        let shown = (self.choices.len() as f32).min(MOST_ROWS);
        let (this, choices, selected) = (cx.weak_entity(), self.choices.clone(), self.selected);
        uniform_list("choices", choices.len(), move |range, _, cx| {
            let rows = range.filter_map(|index| {
                let this = this.clone();
                let row = Self::row(choices.get(index)?, index, index == selected, cx);
                Some(row.on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.choose(index, window, cx))
                        .ok();
                }))
            });
            rows.collect()
        })
        .track_scroll(&self.scroll)
        .h(row_height * shown)
    }
}

impl<K: 'static> Focusable for ChoiceList<K> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl<K: 'static> Render for ChoiceList<K> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.choices = Rc::new(self.found(cx));
        self.selected = self.selected.min(self.choices.len().saturating_sub(1));
        let is_empty = self.choices.is_empty();
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(-1, cx)))
            .w(rems_from_px(WIDTH))
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .children(self.title.clone().map(|title| {
                let title = Label::new(title).weight(FontWeight::SEMIBOLD);
                div().px(ROW_PADDING).pt(rems_from_px(4.)).child(title)
            }))
            .child(self.field.clone())
            .when(!is_empty, |list| list.child(self.rows(cx)))
            .when(is_empty, |list| {
                let text = Label::new(self.empty_text.clone());
                let text = text.size(LabelSize::Small).tone(Tone::Muted).lines(2);
                list.child(div().px(ROW_PADDING).pb(rems_from_px(4.)).child(text))
            })
    }
}
