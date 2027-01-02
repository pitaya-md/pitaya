//! The pictures of a vault in tabs, where the user can look at every part of them.

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, ParentElement, PinchEvent, Pixels, Point, Render, RenderImage, Resource, Role,
    ScrollEvent, SharedString, Size, StatefulInteractiveElement, Styled, StyledImage, Subscription,
    Task, Window, canvas, div, img, px,
};
use language::tr;
use picture_limits::{PictureLoader, SMOOTHING, Unshown};
use ui::{Button, ButtonVariant, Camera, IconName, Label, Spinner, ThemeContext, Tone, ZOOM_STEP};
use vault::VaultPath;
use workspace::{
    IdTaken, Item, ItemEvent, ItemKind, ItemKinds, OpenVault, OpenVaultEvent,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
    moved_path,
};

language::translations!();

const KIND: &str = "image";
const LARGEST_AT_FIRST: f64 = 1.;
const LINE_HEIGHT: Pixels = px(20.);

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this tab has no file"))]
struct NoFile;

/// Adds the kind of tab. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    let kind = ItemKind::new(KIND, tr!("Image"), |request, _, cx| {
        let view = request.location.path.clone().map(|path| {
            let vault = request.vault.clone();
            cx.new(|cx| ImageView::new(vault, path, cx))
        });
        Task::ready(view.ok_or_else(|| NoFile.into()))
    });
    let kind = kind
        .icon(IconName::Image)
        .opens(|path: &VaultPath| markdown::is_image(path.as_str()));
    ItemKinds::add(kind, cx)
}

struct ImageView {
    vault: Entity<OpenVault>,
    path: VaultPath,
    /// Without the enlargement of the screen.
    size: Size<f64>,
    camera: Option<Camera>,
    /// Whether all of the picture shows, also when the window gets another size.
    is_whole: bool,
    bounds: Bounds<Pixels>,
    drag: Option<Drag>,
    focus: FocusHandle,
    _subscription: Subscription,
}

struct Drag {
    from: Point<Pixels>,
    camera: Camera,
}

impl EventEmitter<ItemEvent> for ImageView {}

impl Focusable for ImageView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for ImageView {
    fn title(&self, _: &App) -> SharedString {
        self.path.name().to_owned().into()
    }
}

impl ImageView {
    fn new(vault: Entity<OpenVault>, path: VaultPath, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&vault, |this, _, event, cx| {
            if let OpenVaultEvent::Moved { from, to } = event
                && let Some(path) = moved_path(&this.path, from, to)
            {
                this.path = path;
                cx.emit(ItemEvent::Changed);
                cx.notify();
            }
        });
        Self {
            vault,
            path,
            size: Size::default(),
            camera: None,
            is_whole: true,
            bounds: Bounds::default(),
            drag: None,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn fit(&mut self) {
        let is_known = self.size.width > 0. && self.bounds.size.width > Pixels::ZERO;
        if self.is_whole && is_known {
            let area = [0., 0., self.size.width, self.size.height];
            self.camera = Some(Camera::around(area, self.bounds, LARGEST_AT_FIRST));
        }
    }

    fn take(&mut self, picture: &RenderImage) {
        let is_drawing = self.path.as_str().to_ascii_lowercase().ends_with(".svg");
        let smoothing = if is_drawing { f64::from(SMOOTHING) } else { 1. };
        let size = picture.size(0).map(|side| f64::from(side.0) / smoothing);
        if self.size != size {
            self.size = size;
            self.fit();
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

    fn on_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.drag = self.camera.map(|camera| Drag {
            from: event.position,
            camera,
        });
        cx.notify();
    }

    fn on_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some(drag) = &self.drag {
            self.look(drag.camera.moved(event.position - drag.from), cx);
        }
    }

    fn on_release(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    fn set_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.fit();
            // The size is known while the window draws, when a change does not make it draw again.
            let view = cx.weak_entity();
            cx.defer(move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            });
        }
    }

    fn canvas(
        &mut self,
        picture: Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        self.take(&picture);
        let view = cx.entity();
        let listeners = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, cx| {
                view.update(cx, |this, cx| this.set_bounds(bounds, cx));
                let dragged = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        dragged.update(cx, |this, cx| this.on_drag(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        view.update(cx, |this, cx| this.on_release(cx));
                    }
                });
            },
        );
        let picture = self.camera.map(|camera| {
            let from = camera.shown((0., 0.));
            let to = camera.shown((self.size.width, self.size.height));
            img(picture)
                .id("picture")
                .object_fit(ObjectFit::Fill)
                .absolute()
                .left(from.x)
                .top(from.y)
                .w(to.x - from.x)
                .h(to.y - from.y)
        });
        div()
            .id("image-canvas")
            .debug_selector(|| "image-canvas".into())
            .role(Role::Image)
            .aria_label(self.title(cx))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if self.drag.is_some() {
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
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let zoom = self.camera.map_or(1., |camera| camera.zoom);
        let zoom = SharedString::from(format!("{}%", (zoom * 100.).round()));
        let size = (self.size.width > 0.).then(|| {
            let size = format!("{} × {}", self.size.width, self.size.height);
            Label::new(size).tone(Tone::Muted)
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .child(div().flex_1().min_w_0().children(size))
            .child(
                Button::icon_only("image-smaller", IconName::Minus, tr!("Zoom Out"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, None, cx))),
            )
            .child(
                Button::new("image-zoom", zoom)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| this.show_all(cx))),
            )
            .child(
                Button::icon_only("image-larger", IconName::Plus, tr!("Zoom In"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
            )
    }

    fn unshown(&self, problem: &Unshown, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let reason = match problem {
            Unshown::TooLarge => tr!("This picture is too large to show here"),
            Unshown::Other(_) => tr!("This picture cannot be shown"),
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(Label::new(reason).tone(Tone::Muted))
            .child(
                Button::new("image-elsewhere", tr!("Open in Default App"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.open_with_system(&this.file(cx));
                    })),
            )
    }

    fn file(&self, cx: &App) -> std::path::PathBuf {
        self.vault.read(cx).vault().location_of(&self.path)
    }
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = Resource::Path(self.file(cx).into());
        let body = match window.use_asset::<PictureLoader>(&resource, cx) {
            Some(Ok(picture)) => self.canvas(picture, cx).into_any_element(),
            read => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(match &read {
                    Some(Err(problem)) => self.unshown(problem, cx).into_any_element(),
                    _ => Spinner::new("image-reading", tr!("Opening Picture")).into_any_element(),
                })
                .into_any_element(),
        };
        div()
            .key_context("ImageView")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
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
