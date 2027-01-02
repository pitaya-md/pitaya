use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, Decorations, Div, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, ResizeEdge, SharedString, Styled, Tiling, Window, WindowButton,
    WindowControlArea, div, prelude::FluentBuilder, px,
};
use language::tr;

use crate::{Button, IconName, Label, ThemeContext, ThemeFont, Tone, rems_from_px};

type OnClose = Rc<dyn Fn(&mut Window, &mut App)>;

const BAR_HEIGHT: Pixels = px(34.);
/// How close to its edge the pointer sizes a window.
const EDGE: Pixels = px(5.);
const CORNER: Pixels = px(12.);

const BUTTON_GAP: Pixels = px(4.);

/// The buttons of a window on macOS, from its left edge to what may come next to them.
const TRAFFIC_LIGHTS: Pixels = px(84.);

/// An end of the row at the top of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSide {
    Left,
    Right,
}

/// The room that the system's own buttons take at the left of the window's top edge. They are there
/// only on macOS, and not in full screen.
pub fn traffic_lights(window: &Window) -> Pixels {
    if cfg!(target_os = "macos") && !window.is_fullscreen() {
        TRAFFIC_LIGHTS
    } else {
        Pixels::ZERO
    }
}

/// The room that [`window_buttons`] takes.
pub fn window_buttons_width(side: WindowSide, window: &Window, cx: &App) -> Pixels {
    let metrics = &cx.theme().metrics;
    let count = buttons_at(side, window, cx).len();
    let gaps = metrics.scaled(BUTTON_GAP) * count.saturating_sub(1);
    metrics.control_height * count + gaps
}

/// The buttons that close and size a window, where the system leaves them to the app: on Windows,
/// and where a desktop for Linux wants it, on the side that the desktop names.
pub fn window_buttons(
    side: WindowSide,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Option<Div> {
    let buttons = buttons_at(side, window, cx);
    if buttons.is_empty() {
        return None;
    }
    let on_close: OnClose = Rc::new(on_close);
    let buttons = buttons.into_iter().map(|button| {
        let (area, element) = match button {
            WindowButton::Minimize => {
                let button = Button::icon_only("window-minimize", IconName::Minus, tr!("Minimize"));
                let button = button.on_click(|_, window, _| window.minimize_window());
                (WindowControlArea::Min, button)
            }
            WindowButton::Maximize => {
                let (label, icon) = if window.is_maximized() {
                    (tr!("Restore", context: "window"), IconName::Copy)
                } else {
                    (tr!("Maximize"), IconName::Square)
                };
                let button = Button::icon_only("window-zoom", icon, label);
                let button = button.on_click(|_, window, _| window.zoom_window());
                (WindowControlArea::Max, button)
            }
            WindowButton::Close => {
                let on_close = on_close.clone();
                let button = Button::icon_only("window-close", IconName::Close, tr!("Close"));
                let button = button.on_click(move |_, window, cx| on_close(window, cx));
                (WindowControlArea::Close, button)
            }
        };
        div().window_control_area(area).child(element)
    });
    Some(
        div()
            .debug_selector(|| "window-buttons".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(4.))
            .children(buttons),
    )
}

fn buttons_at(side: WindowSide, window: &Window, cx: &App) -> Vec<WindowButton> {
    let is_ours = matches!(window.window_decorations(), Decorations::Client { .. });
    if cfg!(target_os = "macos") || !(is_ours || cfg!(target_os = "windows")) {
        return Vec::new();
    }
    let buttons = match (cx.button_layout(), side) {
        (Some(layout), WindowSide::Left) => layout.left.into_iter().flatten().collect(),
        (Some(layout), WindowSide::Right) => layout.right.into_iter().flatten().collect(),
        (None, WindowSide::Left) => Vec::new(),
        (None, WindowSide::Right) => vec![
            WindowButton::Minimize,
            WindowButton::Maximize,
            WindowButton::Close,
        ],
    };
    let can = window.window_controls();
    let works = |button: &WindowButton| match button {
        WindowButton::Minimize => can.minimize && window.is_minimizable(),
        WindowButton::Maximize => can.maximize && window.is_resizable(),
        WindowButton::Close => true,
    };
    buttons.into_iter().filter(works).collect()
}

/// A part of the window that moves it, as its title bar would.
pub fn title_bar_area() -> Div {
    div()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count < 2 {
                window.start_window_move();
            } else if cfg!(target_os = "macos") {
                window.titlebar_double_click();
            } else {
                window.zoom_window();
            }
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            window.show_window_menu(event.position);
        })
}

/// Puts a title bar with buttons above the content of a window, and edges that size it, where the
/// system leaves both to the app, as GNOME does on Wayland. Elsewhere it is only the content.
pub fn window_frame(
    title: impl Into<SharedString>,
    content: impl IntoElement,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> AnyElement {
    if !matches!(window.window_decorations(), Decorations::Client { .. }) {
        return content.into_any_element();
    }
    let framed = div()
        .size_full()
        .flex()
        .flex_col()
        .child(title_bar(title.into(), Rc::new(on_close), window, cx))
        .child(div().flex_1().min_h_0().w_full().child(content));
    window_edges(framed, window, cx)
}

/// As [`window_frame`], for content that has the [`window_buttons`] in a row of its own.
pub fn window_edges(content: impl IntoElement, window: &Window, cx: &App) -> AnyElement {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return content.into_any_element();
    };
    div()
        .relative()
        .size_full()
        // Nothing else parts it from a window of the same color below it.
        .when(tiling != Tiling::tiled(), |frame| {
            frame.border_1().border_color(cx.theme().colors.border)
        })
        .child(content)
        .children(edges(tiling))
        .into_any_element()
}

fn title_bar(
    title: SharedString,
    on_close: OnClose,
    window: &Window,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let buttons = |side| {
        let on_close = on_close.clone();
        window_buttons(side, move |window, cx| on_close(window, cx), window, cx)
    };
    div()
        .flex_none()
        .h(BAR_HEIGHT)
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .bg(theme.colors.sidebar)
        .theme_font(&theme.fonts.ui)
        .text_size(theme.metrics.font_size)
        .text_color(theme.colors.text)
        // A click leaves the keyboard with the note.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .children(buttons(WindowSide::Left))
        .child(
            title_bar_area()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(Label::new(title).tone(Tone::Muted)),
        )
        .children(buttons(WindowSide::Right))
}

/// The corners come last, so that they lie over the sides.
fn edges(tiling: Tiling) -> impl Iterator<Item = Div> {
    let (across, down) = (CursorStyle::ResizeLeftRight, CursorStyle::ResizeUpDown);
    let (falling, rising) = (
        CursorStyle::ResizeUpLeftDownRight,
        CursorStyle::ResizeUpRightDownLeft,
    );
    let sides = [
        (!tiling.top).then(|| resizer(ResizeEdge::Top, down).top_0().w_full().h(EDGE)),
        (!tiling.bottom).then(|| {
            resizer(ResizeEdge::Bottom, down)
                .bottom_0()
                .w_full()
                .h(EDGE)
        }),
        (!tiling.left).then(|| resizer(ResizeEdge::Left, across).left_0().h_full().w(EDGE)),
        (!tiling.right).then(|| {
            resizer(ResizeEdge::Right, across)
                .right_0()
                .h_full()
                .w(EDGE)
        }),
    ];
    let corner = |edge, cursor| resizer(edge, cursor).size(CORNER);
    let corners = [
        (!tiling.top && !tiling.left)
            .then(|| corner(ResizeEdge::TopLeft, falling).top_0().left_0()),
        (!tiling.top && !tiling.right)
            .then(|| corner(ResizeEdge::TopRight, rising).top_0().right_0()),
        (!tiling.bottom && !tiling.left)
            .then(|| corner(ResizeEdge::BottomLeft, rising).bottom_0().left_0()),
        (!tiling.bottom && !tiling.right).then(|| {
            corner(ResizeEdge::BottomRight, falling)
                .bottom_0()
                .right_0()
        }),
    ];
    sides.into_iter().chain(corners).flatten()
}

fn resizer(edge: ResizeEdge, cursor: CursorStyle) -> Div {
    div().absolute().occlude().cursor(cursor).on_mouse_down(
        MouseButton::Left,
        move |_, window, _| {
            window.start_window_resize(edge);
        },
    )
}
