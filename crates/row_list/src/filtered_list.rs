use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, Styled,
    Subscription, Window, div, px,
};
use ui::{SelectNext, TextField, TextFieldEvent, rems_from_px};

use crate::{Row, RowList, RowListEvent};

/// A control beside the field goes to a line of its own rather than squeeze it further.
const NARROWEST_FIELD: Pixels = px(140.);

type Control = Box<dyn Fn(&mut App) -> AnyElement>;

const CONTEXT: &str = "FilteredList";
pub(crate) const IN_FIELD: &str = "FilteredList > Editor";

/// A field over a [`RowList`]. `down` leads from the field into the list, and `enter` opens the
/// first row. The owner filters the rows when this says that the text changed.
pub struct FilteredList<R: Row> {
    field: Entity<TextField>,
    list: Entity<RowList<R>>,
    beside_field: Option<Control>,
    focus: FocusHandle,
    _field_events: Subscription,
}

/// The text of the field is another one.
pub struct FilterChanged;

impl<R: Row> EventEmitter<FilterChanged> for FilteredList<R> {}

impl<R: Row> FilteredList<R> {
    pub fn new(
        placeholder: impl Into<SharedString>,
        list: Entity<RowList<R>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = placeholder.into();
        let field = cx
            .new(|cx| TextField::search(placeholder.clone(), window, cx).placeholder(placeholder));
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Changed => cx.emit(FilterChanged),
            TextFieldEvent::Submitted => {
                this.list.update(cx, |list, cx| list.open_first(window, cx));
            }
            TextFieldEvent::Cancelled => {
                this.list.update(cx, |_, cx| cx.emit(RowListEvent::Left));
            }
            TextFieldEvent::Blurred => {}
        });
        Self {
            field,
            list,
            beside_field: None,
            focus: cx.focus_handle(),
            _field_events: events,
        }
    }

    /// Puts a control before the field, such as a choice of what to list.
    pub fn beside_field(mut self, control: impl Fn(&mut App) -> AnyElement + 'static) -> Self {
        self.beside_field = Some(Box::new(control));
        self
    }

    pub fn list(&self) -> &Entity<RowList<R>> {
        &self.list
    }

    /// The text of the field in lower case, without blanks around it.
    pub fn query(&self, cx: &App) -> String {
        self.field.read(cx).text(cx).trim().to_lowercase()
    }

    /// Has the next letters replace the text of the field.
    pub fn focus_field(&self, window: &mut Window, cx: &mut App) {
        let text = self.field.read(cx).text(cx);
        self.field
            .update(cx, |field, cx| field.select(0..text.len(), cx));
        window.focus(&self.field.focus_handle(cx), cx);
    }
}

/// The whole of the field and the list. Use [`FilteredList::focus_field`] to start typing.
impl<R: Row> Focusable for FilteredList<R> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<R: Row> Render for FilteredList<R> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let beside_field = self.beside_field.as_ref().map(|control| control(cx));
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                this.list.update(cx, |list, cx| list.enter(window, cx));
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .children(beside_field)
                    .child(
                        div()
                            .flex_1()
                            .min_w(NARROWEST_FIELD)
                            .child(self.field.clone()),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.list.clone()))
    }
}
