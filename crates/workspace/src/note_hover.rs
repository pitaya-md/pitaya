//! The preview of the note under the mouse, while the command key is held, or the control key
//! outside of macOS. [`NoteSpot`] marks what stands for a note, in any part of the window.

mod card;
mod text;

use std::{panic::Location, rc::Rc, time::Duration};

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Element, ElementId, Entity, Global,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    KeystrokeEvent, LayoutId, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, Render,
    ScrollEvent, Styled, Subscription, Task, WeakEntity, Window, WindowId, anchored, canvas,
    deferred, div, point, px,
};
use markdown_ui::LinkTarget;
use rustc_hash::FxHashMap;
use vault::VaultPath;

use self::card::NoteCard;
pub use self::text::NoteText;
use crate::{open_vault::OpenVault, workspace_view::Workspace};

/// How long the mouse stays over a note before its preview shows.
const SHOW_DELAY: Duration = Duration::from_millis(250);
/// How long the preview stays without the mouse, which may be on its way there.
const HIDE_DELAY: Duration = Duration::from_millis(300);
/// Between the preview and what it is about.
const GAP: Pixels = px(4.);

/// The note that something in the window stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoveredNote {
    /// `place` is the offset in the file that the preview starts at.
    File { path: VaultPath, place: usize },
    /// What a link in the note `from` leads to.
    Link { from: VaultPath, target: LinkTarget },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Below,
    Right,
}

/// Where the mouse is over a note.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    note: HoveredNote,
    bounds: Bounds<Pixels>,
    side: Side,
}

/// The note at a point, and where it is when it is not the whole element.
type FindNote = dyn Fn(Point<Pixels>, &App) -> Option<(HoveredNote, Option<Bounds<Pixels>>)>;
type FindSpot = dyn Fn(Point<Pixels>, &App) -> Option<Spot>;

/// Lets the preview of a note show while the mouse is over an element. It changes nothing else
/// about the element.
pub struct NoteSpot {
    child: AnyElement,
    side: Side,
    find: Rc<FindNote>,
}

impl NoteSpot {
    /// An element that stands for one note, with the preview below it.
    pub fn new(note: HoveredNote, child: impl IntoElement) -> Self {
        Self {
            child: child.into_any_element(),
            side: Side::Below,
            find: Rc::new(move |_, _| Some((note.clone(), None))),
        }
    }

    /// The row of a list, with the preview beside it, where it hides no other rows.
    pub fn row(path: VaultPath, place: usize, child: impl IntoElement) -> Self {
        Self {
            side: Side::Right,
            ..Self::new(HoveredNote::File { path, place }, child)
        }
    }

    /// An element with several notes in it, such as a text with links. `find` gives the note at a
    /// point in the window, and where it is.
    pub fn several(
        child: impl IntoElement,
        find: impl Fn(Point<Pixels>, &App) -> Option<(HoveredNote, Bounds<Pixels>)> + 'static,
    ) -> Self {
        Self {
            child: child.into_any_element(),
            side: Side::Below,
            find: Rc::new(move |position, cx| {
                find(position, cx).map(|(note, bounds)| (note, Some(bounds)))
            }),
        }
    }

    pub(crate) fn beside(self) -> Self {
        Self {
            side: Side::Right,
            ..self
        }
    }
}

impl Element for NoteSpot {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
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
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (find, side, hitbox) = (self.find.clone(), self.side, hitbox.clone());
        let find: Rc<FindSpot> = Rc::new(move |position, cx| {
            let (note, part) = find(position, cx)?;
            let bounds = part.unwrap_or(bounds);
            Some(Spot { note, bounds, side })
        });
        // Before the child, so that a spot inside it is the last to say that it is under the mouse.
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase.capture()
                && hitbox.is_hovered(window)
                && let Some(hover) = NoteHover::of(window, cx)
            {
                hover.update(cx, |hover, _| hover.reached = Some(find.clone()));
            }
        });
        self.child.paint(window, cx);
    }
}

#[derive(Default)]
struct NoteHovers(FxHashMap<WindowId, WeakEntity<NoteHover>>);

impl Global for NoteHovers {}

struct Shown {
    spot: Spot,
    card: Entity<NoteCard>,
}

/// Shows the preview of the note under the mouse, one at a time in a window.
pub(crate) struct NoteHover {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    /// The innermost element with notes that the move of the mouse has reached so far.
    reached: Option<Rc<FindSpot>>,
    /// The one under the mouse since its last move.
    area: Option<Rc<FindSpot>>,
    /// Shows no preview until the mouse was elsewhere or the key is pressed again.
    dismissed: Option<Spot>,
    waiting: Option<(Spot, Task<()>)>,
    shown: Option<Shown>,
    leaving: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl NoteHover {
    pub fn new(
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        let known = &mut cx.default_global::<NoteHovers>().0;
        known.retain(|_, hover| hover.upgrade().is_some());
        known.insert(window.window_handle().window_id(), this);
        let own_window = window.window_handle();
        Self {
            _subscriptions: [
                cx.observe_keystrokes(move |this, event, window, cx| {
                    if window.window_handle() == own_window {
                        this.key_pressed(event, window, cx);
                    }
                }),
                cx.observe_window_activation(window, |this, _, cx| this.hide(cx)),
            ],
            vault,
            workspace,
            reached: None,
            area: None,
            dismissed: None,
            waiting: None,
            shown: None,
            leaving: None,
        }
    }

    fn of(window: &Window, cx: &App) -> Option<Entity<Self>> {
        let known = &cx.try_global::<NoteHovers>()?.0;
        known.get(&window.window_handle().window_id())?.upgrade()
    }

    /// The command key was pressed or released.
    pub fn modifiers_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismissed = None;
        self.follow(window, cx);
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let reached = self.reached.take();
        self.area = reached.filter(|_| event.pressed_button.is_none());
        self.follow(window, cx);
    }

    fn mouse_pressed(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.is_over_card(position, cx) {
            self.dismiss(position, cx);
        }
    }

    fn scrolled(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.is_over_card(position, cx) {
            self.area = None;
            self.hide(cx);
        }
    }

    fn key_pressed(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Letting go of the command key alone counts as a key too.
        if event.keystroke.is_modifier_key() {
            return;
        }
        let shown = self.shown.as_ref();
        let has_focus = shown.is_some_and(|shown| shown.card.read(cx).has_focus(window, cx));
        if !has_focus || event.keystroke.key == "escape" {
            self.dismiss(window.mouse_position(), cx);
            self.area = None;
        }
    }

    fn dismiss(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.dismissed = self.area.as_ref().and_then(|find| find(position, cx));
        self.hide(cx);
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        self.leaving = None;
        if self.shown.take().is_some() {
            cx.notify();
        }
    }

    fn is_over_card(&self, position: Point<Pixels>, cx: &App) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|shown| shown.card.read(cx).bounds().contains(&position))
    }

    /// Shows, keeps or hides the preview for where the mouse is now.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mouse = window.mouse_position();
        if self.is_over_card(mouse, cx) {
            self.waiting = None;
            self.leaving = None;
            return;
        }
        let has_command = window.modifiers().secondary(cx);
        if !has_command && self.shown.is_none() {
            self.waiting = None;
            return;
        }
        let spot = self.area.as_ref().and_then(|find| find(mouse, cx));
        if self.dismissed != spot {
            self.dismissed = None;
        }
        if let Some(shown) = &self.shown {
            if spot.as_ref() == Some(&shown.spot) {
                self.waiting = None;
                self.leaving = None;
                return;
            }
            if self.leaving.is_none() {
                self.leaving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HIDE_DELAY).await;
                    this.update(cx, |this, cx| {
                        this.leaving = None;
                        if this.shown.take().is_some() {
                            cx.notify();
                        }
                    })
                    .ok();
                }));
            }
        }
        let wanted = spot.filter(|spot| has_command && self.dismissed.as_ref() != Some(spot));
        match wanted {
            Some(spot)
                if self
                    .waiting
                    .as_ref()
                    .is_some_and(|(known, _)| *known == spot) => {}
            Some(spot) => self.wait_for(spot, window, cx),
            None => self.waiting = None,
        }
    }

    fn wait_for(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let text = NoteText::load(spot.note.clone(), &self.vault, cx);
        let shown = spot.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SHOW_DELAY).await;
            let Some(text) = text.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.show(shown, text, window, cx))
                .ok();
        });
        self.waiting = Some((spot, task));
    }

    fn show(&mut self, spot: Spot, text: NoteText, window: &mut Window, cx: &mut Context<Self>) {
        let (vault, workspace) = (self.vault.clone(), self.workspace.clone());
        let card = cx.new(|cx| NoteCard::new(text, &vault, workspace, window, cx));
        self.shown = Some(Shown { spot, card });
        self.leaving = None;
        self.waiting = None;
        cx.notify();
    }
}

impl Render for NoteHover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let listen = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let hover = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        hover
                            .update(cx, |hover, cx| hover.mouse_moved(event, window, cx))
                            .ok();
                    }
                });
                let hover = this.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        hover
                            .update(cx, |hover, cx| hover.mouse_pressed(event.position, cx))
                            .ok();
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, |hover, cx| hover.scrolled(event.position, cx))
                            .ok();
                    }
                });
            },
        );
        let card = self.shown.as_ref().map(|shown| {
            let (corner, offset) = match shown.spot.side {
                Side::Below => (gpui::Anchor::BottomLeft, point(Pixels::ZERO, GAP)),
                Side::Right => (gpui::Anchor::TopRight, point(GAP, Pixels::ZERO)),
            };
            let place = anchored()
                .anchor(gpui::Anchor::TopLeft)
                .attach(shown.spot.bounds, corner)
                .offset(offset);
            deferred(place.child(div().occlude().child(shown.card.clone())))
        });
        div().absolute().child(listen).children(card)
    }
}
