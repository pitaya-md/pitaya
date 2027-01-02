use drawing::Sheet;
use editor::actions::KeepPrimarySelection;
use gpui::{
    AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels,
    Rgba, SharedString, Styled, Subscription, Window, div, px,
};
use language::tr;
use ui::{TextField, TextFieldEvent};

use super::{DrawingBoard, writing::measure};

const FIELD_WIDTH: Pixels = px(160.);
const FIELD_HEIGHT: Pixels = px(32.);

/// The field over the name of a frame.
pub(super) struct Naming {
    id: String,
    /// The drawing before the first letter.
    pub before: Sheet,
    field: Entity<TextField>,
    _subscription: Subscription,
}

impl DrawingBoard {
    /// The element at a point, or the frame whose name is there.
    pub(super) fn hit(&self, at: (f64, f64), cx: &Context<Self>) -> Option<String> {
        let element = self.sheet.at(at, self.reach());
        let hit = element.map(str::to_owned);
        hit.or_else(|| self.frame_named_at(at, cx))
    }

    pub(super) fn frame_named_at(&self, at: (f64, f64), cx: &Context<Self>) -> Option<String> {
        let frame = self.sheet.frame_named_at(at, measure(cx.svg_renderer()));
        frame.map(str::to_owned)
    }

    /// The frame whose name the user can change.
    pub(super) fn nameable(&self) -> Option<&str> {
        let only = self.sheet.only(&self.selected);
        only.filter(|id| self.sheet.is_frame(id))
    }

    pub(super) fn edit_name(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.finish_linking(cx);
        self.finish_naming(cx);
        let Some(name) = self.sheet.frame_name(&id).map(str::to_owned) else {
            return;
        };
        if self.is_read_only(cx) {
            return;
        }
        let field = cx.new(|cx| {
            let mut field = TextField::new(tr!("Frame Name"), window, cx);
            field.set_text(&name, cx);
            field.select(0..name.len(), cx);
            field
        });
        let subscription =
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Changed => this.keep_name(cx),
                TextFieldEvent::Submitted => {
                    this.finish_naming(cx);
                    this.focus.focus(window, cx);
                }
                TextFieldEvent::Blurred => this.finish_naming(cx),
                TextFieldEvent::Cancelled => {}
            });
        field.focus_handle(cx).focus(window, cx);
        self.naming = Some(Naming {
            id,
            before: self.sheet.clone(),
            field,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// Puts the name into the note with each key, so that nothing is lost when the app ends.
    fn keep_name(&mut self, cx: &mut Context<Self>) {
        let Some(naming) = &self.naming else {
            return;
        };
        let name = naming.field.read(cx).text(cx);
        if name != self.sheet.frame_name(&naming.id).unwrap_or_default() {
            let sheet = self.sheet.with_frame_name(&naming.id, &name);
            self.write(&self.sheet.clone(), sheet, cx);
        }
    }

    /// Ends the change of a name. All of it is one step of the undo.
    pub(super) fn finish_naming(&mut self, cx: &mut Context<Self>) {
        self.keep_name(cx);
        let Some(Naming { before, .. }) = self.naming.take() else {
            return;
        };
        if !self.sheet.is_same(&before) {
            self.remember(before);
        }
        cx.notify();
    }

    pub(super) fn naming_field(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let naming = self.naming.as_ref()?;
        let [left, top, right, bottom] = self.sheet.name_area(&naming.id)?;
        let camera = self.camera?;
        let (from, to) = (camera.shown((left, top)), camera.shown((right, top)));
        let bottom = camera.shown((left, bottom)).y;
        let height = (bottom - from.y).max(FIELD_HEIGHT);
        let background = Rgba::try_from(self.sheet.background());
        Some(
            div()
                .id(SharedString::from("drawing-frame-name"))
                .absolute()
                .left(from.x)
                .top(bottom - height)
                .w((to.x - from.x).max(FIELD_WIDTH))
                .h(height)
                .flex()
                .flex_col()
                .justify_end()
                .bg(background.map_or(gpui::white(), Into::into))
                .occlude()
                .capture_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                    cx.stop_propagation();
                    this.finish_naming(cx);
                    this.focus.focus(window, cx);
                }))
                .child(naming.field.clone()),
        )
    }
}
