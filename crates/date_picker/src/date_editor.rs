use std::rc::Rc;

use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, Styled, Subscription, Window, div, prelude::FluentBuilder,
};
use language::tr;
use markdown::Date;
use ui::{Button, ButtonVariant, ControlSize, rems_from_px};

use crate::{DatePicked, DatePicker};

type Commit = Rc<dyn Fn(Option<Date>, &mut App)>;

/// A month, and a button that takes the date away.
pub struct DateEditor {
    picker: Entity<DatePicker>,
    has_date: bool,
    commit: Commit,
    _picked: Subscription,
}

impl EventEmitter<DismissEvent> for DateEditor {}

impl DateEditor {
    pub fn new(
        date: Option<Date>,
        today: Date,
        commit: impl Fn(Option<Date>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let picker = cx.new(|cx| DatePicker::new(date, today, cx));
        let picked = cx.subscribe(&picker, |this, _, picked: &DatePicked, cx| {
            this.finish(Some(picked.0), cx);
        });
        Self {
            picker,
            has_date: date.is_some(),
            commit: Rc::new(commit),
            _picked: picked,
        }
    }

    fn finish(&mut self, date: Option<Date>, cx: &mut Context<Self>) {
        (self.commit)(date, cx);
        cx.emit(DismissEvent);
    }
}

impl Focusable for DateEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.focus_handle(cx)
    }
}

impl Render for DateEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let clear = Button::new("clear", tr!("Clear Date"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| this.finish(None, cx)));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(rems_from_px(6.))
            .child(self.picker.clone())
            .when(self.has_date, |editor| editor.child(clear))
    }
}
