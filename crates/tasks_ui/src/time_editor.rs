use std::rc::Rc;

use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, Styled, Subscription, Window, div, prelude::FluentBuilder,
};
use language::tr;
use markdown::ClockTime;
use ui::{
    Button, ButtonVariant, ChoicePill, ChoicePills, ControlSize, Label, LabelSize, TextField,
    TextFieldEvent, Tone, rems_from_px,
};

use tasks::QuickAddText;

/// The hours that a click sets. The field above them takes any other time.
const HOURS: [u8; 4] = [9, 12, 15, 18];
const WIDTH: f32 = 236.;

type Commit = Rc<dyn Fn(Option<ClockTime>, &mut App)>;

/// A field for a time, a few times to click, and a button that takes the time away.
pub(crate) struct TimeEditor {
    field: Entity<TextField>,
    time: Option<ClockTime>,
    is_unclear: bool,
    commit: Commit,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for TimeEditor {}

impl TimeEditor {
    pub fn new(
        time: Option<ClockTime>,
        commit: impl Fn(Option<ClockTime>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            let mut field =
                TextField::new(tr!("Time"), window, cx).placeholder(tr!("9am or 14:30"));
            field.set_text(&time.map_or_else(String::new, |time| time.to_string()), cx);
            field
        });
        Self {
            _typed: cx.subscribe(&field, |this, field, event, cx| match event {
                TextFieldEvent::Changed => {
                    this.is_unclear = false;
                    cx.notify();
                }
                TextFieldEvent::Submitted => {
                    let text = field.read(cx).text(cx);
                    match QuickAddText::read_time(&text) {
                        None if !text.trim().is_empty() => {
                            this.is_unclear = true;
                            cx.notify();
                        }
                        time => this.finish(time, cx),
                    }
                }
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
            field,
            time,
            is_unclear: false,
            commit: Rc::new(commit),
        }
    }

    fn finish(&self, time: Option<ClockTime>, cx: &mut Context<Self>) {
        (self.commit)(time, cx);
        cx.emit(DismissEvent);
    }
}

impl Focusable for TimeEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for TimeEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hours = HOURS.into_iter().filter_map(|hour| ClockTime::new(hour, 0));
        let hours: Vec<_> = hours.collect();
        let selected = hours.iter().position(|hour| Some(*hour) == self.time);
        let labels = hours.iter().map(|hour| ChoicePill::new(hour.to_string()));
        let pills = ChoicePills::new("hours", tr!("Time"), labels.collect::<Vec<_>>(), selected);
        let editor = cx.weak_entity();
        let pills = pills.compact().on_select(move |index, _, cx| {
            let hour = hours.get(index).copied();
            editor.update(cx, |editor, cx| editor.finish(hour, cx)).ok();
        });
        let clear = Button::new("clear", tr!("Clear Time"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| this.finish(None, cx)));
        let unclear = Label::new(tr!("This is not a time"))
            .size(LabelSize::Small)
            .tone(Tone::Error);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(rems_from_px(8.))
            .w(rems_from_px(WIDTH))
            .child(self.field.clone())
            .when(self.is_unclear, |editor| editor.child(unclear))
            .child(pills)
            .when(self.time.is_some(), |editor| editor.child(clear))
    }
}
