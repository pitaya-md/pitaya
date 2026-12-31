use gpui::{
    AnyElement, App, Bounds, CursorStyle, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};
use std::{cell::Cell, panic::Location, rc::Rc};

type LinkAt = dyn Fn(Point<Pixels>) -> Option<usize>;
type OpenLinkAt = dyn Fn(usize, &Modifiers, &mut App);

/// What a click on a link does.
#[derive(Clone)]
pub(crate) struct LinkClicks {
    needs_command: bool,
    open: Rc<OpenLinkAt>,
}

impl LinkClicks {
    /// `open` gets the number of the link that was clicked. With `needs_command`, only a click with
    /// the command key held opens it, or the control key outside of macOS.
    pub fn new(needs_command: bool, open: impl Fn(usize, &Modifiers, &mut App) + 'static) -> Self {
        Self {
            needs_command,
            open: Rc::new(open),
        }
    }
}

/// Makes the links in an element open on a click. Other clicks go through.
pub(crate) struct LinkArea {
    id: ElementId,
    child: AnyElement,
    link_at: Rc<LinkAt>,
    clicks: LinkClicks,
}

impl LinkArea {
    /// `link_at` names the link under a point in the window with a number, which `clicks` gets
    /// when the link is clicked.
    pub fn new(
        id: impl Into<ElementId>,
        child: impl IntoElement,
        link_at: impl Fn(Point<Pixels>) -> Option<usize> + 'static,
        clicks: LinkClicks,
    ) -> Self {
        Self {
            id: id.into(),
            child: child.into_any_element(),
            link_at: Rc::new(link_at),
            clicks,
        }
    }
}

impl Element for LinkArea {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.child.prepaint(window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let pressed =
            window.with_optional_element_state::<Rc<Cell<Option<usize>>>, _>(id, |state, _| {
                let state = state.map(Option::unwrap_or_default);
                (state.clone().unwrap_or_default(), state)
            });
        let link_at = self.link_at.clone();
        let area = hitbox.clone();
        let needs_command = self.clicks.needs_command;
        let link_under = Rc::new(
            move |position, modifiers: &Modifiers, window: &Window, cx: &App| {
                let is_wanted =
                    (!needs_command || modifiers.secondary(cx)) && area.is_hovered(window);
                is_wanted.then(|| link_at(position)).flatten()
            },
        );
        let pointed = link_under(window.mouse_position(), &window.modifiers(), window, cx);
        if pointed.is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        let view = window.current_view();
        window.on_mouse_event({
            let link_under = link_under.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                let now = link_under(event.position, &event.modifiers, window, cx);
                if phase.bubble() && now != pointed {
                    cx.notify(view);
                }
            }
        });
        window.on_mouse_event({
            let link_under = link_under.clone();
            let pressed = pressed.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || event.button != MouseButton::Left {
                    return;
                }
                pressed.set(link_under(event.position, &event.modifiers, window, cx));
                if pressed.get().is_some() {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
        });
        let open = self.clicks.open.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || event.button != MouseButton::Left {
                return;
            }
            let released = link_under(event.position, &event.modifiers, window, cx);
            if let Some(link) = pressed.take()
                && released == Some(link)
            {
                open(link, &event.modifiers, cx);
            }
        });
    }
}
