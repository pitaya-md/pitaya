use std::time::Duration;

use editor::Editor;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, ElementId, Entity, Hitbox, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, RenderOnce, Role, ScrollHandle, StatefulInteractiveElement, Styled,
    Task, Window, canvas, div, fill, point, px, size,
};

use crate::ThemeContext;

/// On both sides of the thumb, when the track has room for it.
const SPACE: Pixels = px(3.0);
const MIN_THUMB_HEIGHT: Pixels = px(24.0);
const TIME_SHOWN: Duration = Duration::from_secs(1);

#[derive(Default)]
struct ScrollbarState {
    /// How far below the top of the thumb the user holds it.
    grab: Option<Pixels>,
    last_offset: Pixels,
    /// Hides the thumb in time. It shows while this runs.
    hide: Option<Task<()>>,
}

impl ScrollbarState {
    fn show_for_a_while(&mut self, cx: &mut Context<Self>) {
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_SHOWN).await;
            this.update(cx, |this, cx| {
                this.hide = None;
                cx.notify();
            })
            .ok();
        }));
    }
}

/// What a scrollbar scrolls.
#[derive(Clone)]
enum Scrolled {
    Area(ScrollHandle),
    Editor(Entity<Editor>),
}

impl Scrolled {
    fn offset(&self, cx: &App) -> Pixels {
        match self {
            Self::Area(area) => -area.offset().y,
            Self::Editor(editor) => editor.read(cx).scroll_top(),
        }
    }

    fn range(&self, cx: &App) -> Pixels {
        match self {
            Self::Area(area) => area.max_offset().y,
            Self::Editor(editor) => editor.read(cx).scroll_range(),
        }
    }

    fn scroll_to(&self, offset: Pixels, window: &mut Window, cx: &mut App) {
        match self {
            Self::Area(area) => {
                area.set_offset(point(area.offset().x, -offset));
                window.refresh();
            }
            Self::Editor(editor) => editor.update(cx, |editor, cx| editor.scroll_to(offset, cx)),
        }
    }
}

/// The vertical position in a scrolled area. It lies over the area's end edge, so it goes after the
/// area in a parent that is `relative`, and shows while the area scrolls or the mouse is over it.
#[derive(IntoElement)]
pub struct Scrollbar {
    id: ElementId,
    scrolled: Scrolled,
}

impl Scrollbar {
    pub fn new(id: impl Into<ElementId>, scroll: ScrollHandle) -> Self {
        Self {
            id: id.into(),
            scrolled: Scrolled::Area(scroll),
        }
    }

    /// The position in the text of an editor, which scrolls by itself.
    pub fn of_editor(id: impl Into<ElementId>, editor: Entity<Editor>) -> Self {
        Self {
            id: id.into(),
            scrolled: Scrolled::Editor(editor),
        }
    }
}

/// Where the thumb is in its track.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thumb {
    top: Pixels,
    height: Pixels,
    /// How far the area scrolls when the thumb moves by one pixel.
    ratio: f32,
}

impl Thumb {
    /// `None` when the whole content is visible.
    fn new(track: Pixels, hidden: Pixels, offset: Pixels) -> Option<Self> {
        if hidden <= px(0.5) || track <= MIN_THUMB_HEIGHT {
            return None;
        }
        let height = (track * (track / (track + hidden))).max(MIN_THUMB_HEIGHT);
        let ratio = hidden / (track - height);
        let scrolled = offset.clamp(px(0.0), hidden);
        Some(Self {
            top: scrolled / ratio,
            height,
            ratio,
        })
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::from((self.id.clone(), "state"));
        let state = window.use_keyed_state(key, cx, |_, _| ScrollbarState::default());
        let scrolled = self.scrolled;
        let hidden = scrolled.range(cx);
        let position = if hidden > px(0.0) {
            f64::from(scrolled.offset(cx) / hidden) * 100.0
        } else {
            0.0
        };
        let bar = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds: Bounds<Pixels>, hitbox: Hitbox, window, cx| {
                let offset = scrolled.offset(cx);
                let Some(thumb) = Thumb::new(bounds.size.height, scrolled.range(cx), offset) else {
                    return;
                };
                state.update(cx, |state, cx| {
                    if state.last_offset != offset {
                        state.last_offset = offset;
                        state.show_for_a_while(cx);
                    }
                });

                let is_hovered = hitbox.is_hovered(window);
                let ScrollbarState { grab, hide, .. } = state.read(cx);
                if is_hovered || grab.is_some() || hide.is_some() {
                    let colors = &cx.theme().colors;
                    let color = if is_hovered || grab.is_some() {
                        colors.scrollbar_hover
                    } else {
                        colors.scrollbar
                    };
                    window.paint_quad(fill(bounds, colors.scrollbar_track));
                    let track = bounds.size.width;
                    let width = (track - SPACE * 2.0).max(track / 2.0);
                    let origin = bounds.origin + point((track - width) / 2.0, thumb.top);
                    let shape = Bounds::new(origin, size(width, thumb.height));
                    let radius = cx.theme().metrics.scrollbar_radius.min(width / 2.0);
                    window.paint_quad(fill(shape, color).corner_radii(radius));
                }
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);

                let scroll_to = {
                    let scrolled = scrolled.clone();
                    move |mouse: Pixels, grab: Pixels, window: &mut Window, cx: &mut App| {
                        let top = mouse - bounds.top() - grab;
                        let offset = (top * thumb.ratio).clamp(px(0.0), scrolled.range(cx));
                        scrolled.scroll_to(offset, window, cx);
                    }
                };
                window.on_mouse_event({
                    let state = state.clone();
                    let hitbox = hitbox.clone();
                    let scroll_to = scroll_to.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        let below_top = event.position.y - bounds.top() - thumb.top;
                        let is_on_thumb = (px(0.0)..=thumb.height).contains(&below_top);
                        let grab = if is_on_thumb {
                            below_top
                        } else {
                            thumb.height / 2.0
                        };
                        state.update(cx, |state, _| state.grab = Some(grab));
                        scroll_to(event.position.y, grab, window, cx);
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event({
                    let state = state.clone();
                    let mut was_hovered = is_hovered;
                    move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        if let Some(grab) = state.read(cx).grab {
                            scroll_to(event.position.y, grab, window, cx);
                            cx.stop_propagation();
                        }
                        let is_hovered = hitbox.is_hovered(window);
                        if is_hovered != was_hovered {
                            was_hovered = is_hovered;
                            state.update(cx, |_, cx| cx.notify());
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && state.read(cx).grab.is_some() {
                        state.update(cx, |state, cx| {
                            state.grab = None;
                            cx.notify();
                        });
                    }
                });
            },
        );
        div()
            .id(self.id)
            .role(Role::ScrollBar)
            .aria_numeric_value(position)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(100.0)
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(cx.theme().metrics.scrollbar_width)
            .child(bar.size_full())
    }
}
