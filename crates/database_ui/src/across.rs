use std::{cell::RefCell, rc::Rc};

use gpui::{
    DispatchPhase, Div, ElementId, HitboxBehavior, InteractiveElement, IntoElement, IsZero,
    OngoingScroll, ParentElement, Pixels, ScrollEvent, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, canvas, div, point, px,
};

/// An area that scrolls sideways and holds lists that scroll up and down. Each gesture moves only
/// one of the two.
#[derive(Clone, Default)]
pub(crate) struct Across {
    area: ScrollHandle,
    gesture: Rc<RefCell<OngoingScroll>>,
}

impl Across {
    pub fn handle(&self) -> &ScrollHandle {
        &self.area
    }

    pub fn show_item(&self, index: usize) {
        self.area.scroll_to_item(index);
    }

    /// Says whether there was something to scroll.
    pub fn scroll_by(&self, distance: Pixels) -> bool {
        let before = self.area.offset();
        let after = (before.x + distance).clamp(-self.area.max_offset().x, px(0.));
        self.area.set_offset(point(after, before.y));
        after != before.x
    }

    /// The area itself. It goes into [`Self::view`] with its children.
    pub fn area(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        div()
            .id(id)
            .size_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.area)
    }

    pub fn view(&self, area: Stateful<Div>) -> Div {
        div()
            .relative()
            .size_full()
            .child(area)
            .child(self.gestures())
    }

    /// Takes the sideways gestures before the lists under the mouse see them, because a list also
    /// follows the small part of them that goes up or down.
    fn gestures(&self) -> impl IntoElement + use<> {
        let across = self.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let (view, line_height) = (window.current_view(), window.line_height());
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let mut delta = event.delta.pixel_delta(line_height);
                    if event.delta.precise() {
                        let mut gesture = across.gesture.borrow_mut();
                        gesture.filter(&mut delta, event.touch_phase);
                    }
                    if !delta.x.is_zero() && delta.y.is_zero() {
                        if across.scroll_by(delta.x) {
                            cx.notify(view);
                        }
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
