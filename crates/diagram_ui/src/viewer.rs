use std::{collections::HashSet, sync::Arc};

use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PinchEvent, Pixels, Point, Render, Role, ScrollEvent,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
    px,
};
use language::tr;
use mermaid::Svg;
use ui::{
    Button, ButtonVariant, Camera, IconName, Label, ModalKind, Spinner, ThemeContext, Tone,
    ZOOM_STEP,
};
use workspace::{
    Workspace,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
};

use crate::{
    layer::{Layer, Of, Shot},
    view::{DIAGRAM, DiagramView, EMPTY, State, link_area},
};

/// A small diagram becomes this much larger when it opens.
const LARGEST_AT_FIRST: f64 = 2.;
const LINE_HEIGHT: Pixels = px(20.);
/// A shorter drag was meant to be a click.
const SHORTEST_DRAG: f64 = 3.;

/// A Mermaid diagram in a window over its note or in a tab, where the user can look at every part of it.
pub struct DiagramViewer {
    view: Entity<DiagramView>,
    is_in_dialog: bool,
    diagram: Option<Arc<Svg>>,
    version: u64,
    camera: Option<Camera>,
    /// Whether all of the diagram shows, also when the window gets another size.
    is_whole: bool,
    bounds: Bounds<Pixels>,
    drag: Option<Drag>,
    layer: Layer,
    focus: FocusHandle,
}

struct Drag {
    from: Point<Pixels>,
    camera: Camera,
    has_moved: bool,
    is_over: bool,
}

impl EventEmitter<DismissEvent> for DiagramViewer {}

impl Focusable for DiagramViewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub(crate) fn show_diagram(
    workspace: &mut Workspace,
    view: Entity<DiagramView>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let focus = cx.focus_handle();
    let viewer = cx.new(|cx| DiagramViewer::new(view, focus.clone(), true, cx));
    workspace.open_modal(ModalKind::Dialog, DIAGRAM, viewer, window, cx);
    window.focus(&focus, cx);
}

impl DiagramViewer {
    pub(crate) fn new(
        view: Entity<DiagramView>,
        focus: FocusHandle,
        is_in_dialog: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&view, |this, _, cx| this.follow(cx)).detach();
        cx.on_release(|this, cx| this.layer.clear(cx)).detach();
        let mut this = Self {
            view,
            is_in_dialog,
            diagram: None,
            version: 0,
            camera: None,
            is_whole: true,
            bounds: Bounds::default(),
            drag: None,
            layer: Layer::default(),
            focus,
        };
        this.follow(cx);
        this
    }

    /// Whether the part that shows is painted.
    pub fn is_painted(&self) -> bool {
        self.layer.shot().map(|shot| shot.version) == Some(self.version)
    }

    pub fn zoom(&self) -> f64 {
        self.camera.map_or(1., |camera| camera.zoom)
    }

    /// Shows the diagram that the note has now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let diagram = match self.view.read(cx).state() {
            State::Ready(parsed) => parsed.diagram().cloned(),
            _ => None,
        };
        let is_same = match (&self.diagram, &diagram) {
            (Some(before), Some(now)) => Arc::ptr_eq(before, now),
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            self.diagram = diagram;
            self.version += 1;
            self.fit();
        }
        cx.notify();
    }

    fn fit(&mut self) {
        let has_room = self.bounds.size.width > Pixels::ZERO;
        if let Some(diagram) = self.diagram.as_ref().filter(|_| self.is_whole && has_room) {
            let area = [0., 0., diagram.width, diagram.height];
            self.camera = Some(Camera::around(area, self.bounds, LARGEST_AT_FIRST));
        }
    }

    fn show_all(&mut self, cx: &mut Context<Self>) {
        self.is_whole = true;
        self.fit();
        cx.notify();
    }

    fn look(&mut self, camera: Camera, cx: &mut Context<Self>) {
        self.camera = Some(camera);
        self.is_whole = false;
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f64, fixed: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let fixed = fixed.unwrap_or_else(|| self.bounds.center());
        if let Some(camera) = self.camera {
            self.look(camera.zoomed(camera.zoom * factor, fixed, self.bounds), cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(LINE_HEIGHT);
        if event.modifiers.platform || event.modifiers.control {
            let factor = (f64::from(delta.y) / 200.).exp();
            self.zoom_by(factor, Some(event.position), cx);
        } else if let Some(camera) = self.camera {
            self.look(camera.moved(delta), cx);
        }
    }

    fn on_press(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.drag = self.camera.map(|camera| Drag {
            from: event.position,
            camera,
            has_moved: false,
            is_over: false,
        });
        cx.notify();
    }

    fn on_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_mut().filter(|drag| !drag.is_over) else {
            return;
        };
        let by = event.position - drag.from;
        drag.has_moved |= by.magnitude() >= SHORTEST_DRAG;
        if drag.has_moved {
            let camera = drag.camera.moved(by);
            self.look(camera, cx);
        }
    }

    fn on_release(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.drag {
            drag.is_over = true;
            cx.notify();
        }
    }

    /// A drag that ends on a link did not mean the link.
    fn follow_link(&mut self, address: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.as_ref().is_some_and(|drag| drag.has_moved) {
            return;
        }
        cx.emit(DismissEvent);
        self.view
            .update(cx, |view, cx| view.follow(address, window, cx));
    }

    fn set_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.fit();
            // The size is known while the window draws, when a change does not make it draw again.
            let viewer = cx.weak_entity();
            cx.defer(move |cx| {
                viewer.update(cx, |_, cx| cx.notify()).ok();
            });
        }
    }

    fn paint(&mut self, diagram: &Arc<Svg>, scale_factor: f64, cx: &mut Context<Self>) {
        let Some(camera) = self.camera else {
            return;
        };
        let mut shot = Shot {
            version: self.version,
            area: camera.painted(self.bounds),
            scale: camera.zoom * scale_factor,
            of: Of::AllBut(HashSet::new()),
        };
        self.layer.keep_area(&mut shot, camera.area(self.bounds));
        let diagram = diagram.clone();
        self.layer.want(
            shot,
            move |shot| diagram.part(shot.area),
            |this: &mut Self| &mut this.layer,
            cx,
        );
    }

    fn canvas(
        &mut self,
        diagram: &Arc<Svg>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scale_factor = f64::from(window.scale_factor());
        self.paint(diagram, scale_factor, cx);
        let viewer = cx.entity();
        let listeners = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, cx| {
                viewer.update(cx, |this, cx| this.set_bounds(bounds, cx));
                let dragged = viewer.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        dragged.update(cx, |this, cx| this.on_drag(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        viewer.update(cx, |this, cx| this.on_release(cx));
                    }
                });
            },
        );
        let picture = self
            .camera
            .and_then(|camera| self.layer.element(&camera, scale_factor));
        let links = self.camera.map(|camera| {
            let from = camera.shown((0., 0.));
            let to = camera.shown((diagram.width, diagram.height));
            let links = diagram.links.iter().enumerate().map(|(number, link)| {
                let address = link.address.clone();
                link_area(number, &link.address, link.area).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.follow_link(address.clone(), window, cx);
                    },
                ))
            });
            div()
                .absolute()
                .left(from.x)
                .top(from.y)
                .w(to.x - from.x)
                .h(to.y - from.y)
                .children(links)
        });
        let words = window
            .is_a11y_active()
            .then(|| self.view.update(cx, |view, cx| view.read_aloud(cx)));
        let is_dragged = self.drag.as_ref().is_some_and(|drag| !drag.is_over);
        div()
            .id("diagram-canvas")
            .debug_selector(|| "diagram-canvas".into())
            .role(Role::Image)
            .when_some(words, |canvas, words| canvas.aria_label(words))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if is_dragged {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom_by(1. + f64::from(event.delta), Some(event.position), cx);
            }))
            .child(listeners.absolute().size_full())
            .children(picture)
            .children(links)
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let zoom = SharedString::from(format!("{}%", (self.zoom() * 100.).round()));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .child(div().flex_1().min_w_0().child(Label::new(DIAGRAM)))
            .child(
                Button::icon_only("diagram-smaller", IconName::Minus, tr!("Zoom Out"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, None, cx))),
            )
            .child(
                Button::new("diagram-zoom", zoom)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| this.show_all(cx))),
            )
            .child(
                Button::icon_only("diagram-larger", IconName::Plus, tr!("Zoom In"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
            )
            .when(self.is_in_dialog, |bar| {
                bar.child(
                    Button::icon_only(
                        "diagram-viewer-tab",
                        IconName::ExternalLink,
                        tr!("Open in Tab"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.emit(DismissEvent);
                        this.view.update(cx, |view, cx| view.open_tab(window, cx));
                    })),
                )
                .child(
                    Button::icon_only("diagram-close", IconName::Close, tr!("Close"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
            })
    }
}

impl Render for DiagramViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.keep_up(cx));
        let body = match self.diagram.clone() {
            Some(diagram) => self.canvas(&diagram, window, cx).into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(match self.view.read(cx).state() {
                    State::Waiting => {
                        Spinner::new("diagram-reading", tr!("Opening Picture")).into_any_element()
                    }
                    State::Broken(reason) => Label::new(reason.clone())
                        .tone(Tone::Muted)
                        .into_any_element(),
                    State::Empty(_) | State::Ready(_) => {
                        Label::new(EMPTY).tone(Tone::Muted).into_any_element()
                    }
                })
                .into_any_element(),
        };
        div()
            .key_context("DiagramViewer")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .when(self.is_in_dialog, |viewer| {
                let size = window.viewport_size();
                viewer.w(size.width * 0.9).h(size.height * 0.85)
            })
            .on_action(
                cx.listener(|this, _: &IncreaseFontSize, _, cx| this.zoom_by(ZOOM_STEP, None, cx)),
            )
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.zoom_by(1. / ZOOM_STEP, None, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| this.show_all(cx)))
            .child(self.bar(cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}
