use std::rc::Rc;

use editor::actions::KeepPrimarySelection;
use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div,
};
use language::Name;
use ui::{ControlSize, KeepTyped, Label, LabelSize, TextField, TextFieldEvent, Tone, rems_from_px};

const WIDTH: f32 = 228.;

type Check = Rc<dyn Fn(&str, &App) -> Option<SharedString>>;
type Commit = Rc<dyn Fn(String, &mut App)>;

/// A field for one value, for a [`ui::Popover`]. `enter` and a press outside keep the text, and
/// `escape` does not.
pub struct TextEditor {
    field: Entity<TextField>,
    before: String,
    check: Check,
    commit: Commit,
    problem: Option<SharedString>,
    is_done: bool,
    _field_events: Subscription,
}

impl EventEmitter<DismissEvent> for TextEditor {}

impl TextEditor {
    /// `check` says why a text cannot be the value.
    pub fn new(
        label: impl Into<Name>,
        text: String,
        check: impl Fn(&str, &App) -> Option<SharedString> + 'static,
        commit: impl Fn(String, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            let mut field = TextField::new(label, window, cx).size(ControlSize::Small);
            field.set_text(&text, cx);
            field
        });
        let events = cx.subscribe(&field, |this, _, event, cx| match event {
            TextFieldEvent::Submitted => this.submit(cx),
            TextFieldEvent::Changed => {
                this.problem = None;
                cx.notify();
            }
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        cx.on_release(|this, cx| {
            let text = this.field.read(cx).text(cx);
            if !this.is_done && text != this.before {
                (this.commit)(text, cx);
            }
        })
        .detach();
        Self {
            field,
            before: text,
            check: Rc::new(check),
            commit: Rc::new(commit),
            problem: None,
            is_done: false,
            _field_events: events,
        }
    }

    /// A text that cannot be the value goes on too, so that its window does not close without a
    /// question.
    fn keep_typed(&mut self, cx: &mut Context<Self>) {
        if self.is_done {
            return;
        }
        self.submit(cx);
        let text = self.field.read(cx).text(cx);
        if !self.is_done && text != self.before {
            (self.commit)(text, cx);
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).text(cx);
        self.problem = (self.check)(&text, cx);
        if self.problem.is_none() {
            self.is_done = true;
            if text != self.before {
                (self.commit)(text, cx);
            }
            cx.emit(DismissEvent);
        }
        cx.notify();
    }
}

impl Focusable for TextEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for TextEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone();
        let problem = problem.map(|text| Label::new(text).size(LabelSize::Small).tone(Tone::Error));
        div()
            .on_action(cx.listener(|this, _: &KeepPrimarySelection, _, cx| {
                this.is_done = true;
                cx.propagate();
            }))
            .on_action(cx.listener(|this, _: &KeepTyped, _, cx| this.keep_typed(cx)))
            .w(rems_from_px(WIDTH))
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(self.field.clone())
            .children(problem)
    }
}
