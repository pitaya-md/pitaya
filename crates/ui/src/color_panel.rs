use std::{cell::Cell, rc::Rc, time::Duration};

use css::Color;
use futures::{StreamExt, channel::mpsc, stream::BoxStream};
use gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Global, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, black, canvas, div, hsla,
    linear_color_stop, linear_gradient, px, relative, size, white,
};
use language::tr;
use theme::parse_option_color;

use crate::control::focus_ring;
use crate::{
    Cancel, SelectNext, SelectPrevious, TextField, TextFieldEvent, ThemeContext, ThemeFont,
    actions, rems_from_px, set_rem_size, window_frame,
};

/// How long the person rests on a color before it counts. A panel tells every color on the way.
const REST: Duration = Duration::from_millis(120);

/// The panel that is open. The app has one, as the system does.
#[derive(Default)]
struct OpenPanel {
    /// Tells the panel that is open from those before it.
    turn: usize,
    system: Option<native_ui::ColorPanel>,
    _source_closed: Option<Subscription>,
}

impl Global for OpenPanel {}

fn close_panel(cx: &mut App) {
    let open = cx.default_global::<OpenPanel>();
    open.system = None;
    open._source_closed = None;
    let windows = cx.windows().into_iter();
    let panels: Vec<WindowHandle<Panel>> = windows.filter_map(|it| it.downcast()).collect();
    for panel in panels {
        panel.update(cx, |_, window, _| window.remove_window()).ok();
    }
}

fn is_open(turn: usize, cx: &mut App) -> bool {
    cx.default_global::<OpenPanel>().turn == turn
}

/// Lets the person choose any color, in the panel of the system or, where it has none, in one of the
/// app. `label` says what the color is for.
///
/// `on_change` hears each color that the person rests on. The panel stays open after the control
/// that opened it goes away, so `on_change` must not need that control. It closes with `window`, and
/// when another color is chosen. No panel shows how translucent a color is, so that stays as it was.
pub fn pick_color(
    label: impl Into<SharedString>,
    color: Option<Color>,
    on_change: impl Fn(Color, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    close_panel(cx);
    let start = color.filter(|color| color.alpha > 0.);
    let start = start.unwrap_or(cx.theme().source().tokens.semantic.accent.default);
    let source = window.window_handle().window_id();
    let source_closed = cx.on_window_closed(move |cx, closed| {
        if closed == source {
            close_panel(cx);
        }
    });
    let open = cx.default_global::<OpenPanel>();
    open.turn += 1;
    open._source_closed = Some(source_closed);
    let turn = open.turn;
    let [red, green, blue, _] = start.to_rgba8();
    let mut colors = match native_ui::show_color_panel([red, green, blue], window) {
        Some((panel, colors)) => {
            cx.default_global::<OpenPanel>().system = Some(panel);
            let colors = colors
                .map(|[red, green, blue]| Color::rgb(u32::from_be_bytes([0, red, green, blue])));
            colors.boxed()
        }
        None => open_own(label.into(), start, turn, cx),
    };
    cx.spawn(async move |cx| {
        while let Some(mut color) = colors.next().await {
            loop {
                cx.background_executor().timer(REST).await;
                let mut newest = None;
                while let Some(Some(next)) = futures::FutureExt::now_or_never(colors.next()) {
                    newest = Some(next);
                }
                match newest {
                    Some(next) => color = next,
                    None => break,
                }
            }
            let color = Color {
                alpha: start.alpha,
                ..color
            };
            cx.update(|cx| on_change(color, cx));
        }
    })
    .detach();
}

const PANEL_WIDTH: Pixels = px(264.);
const PANEL_HEIGHT: Pixels = px(300.);

fn open_own(
    label: SharedString,
    color: Color,
    turn: usize,
    cx: &mut App,
) -> BoxStream<'static, Color> {
    let (sender, colors) = mpsc::unbounded();
    let bounds = Bounds::centered(None, size(PANEL_WIDTH, PANEL_HEIGHT), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(label.clone()),
            ..Default::default()
        }),
        kind: WindowKind::Floating,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(crate::app_id(cx).to_owned()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        cx.new(|cx| Panel::new(label, color, sender, window, cx))
    });
    cx.spawn(async move |cx| match opened.await {
        Ok(panel) => cx.update(|cx| {
            if !is_open(turn, cx) {
                panel.update(cx, |_, window, _| window.remove_window()).ok();
            }
        }),
        Err(error) => log::error!("could not open the color panel: {error:#}"),
    })
    .detach();
    colors.boxed()
}

/// A color as hue, saturation and value, each up to 1, which is how the panel lays colors out. Grey
/// has no hue and black no saturation, so the panel keeps them while the person passes through.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    hue: f32,
    saturation: f32,
    value: f32,
}

impl Hsv {
    fn new(color: Color) -> Self {
        let channels = [color.red, color.green, color.blue].map(|channel| channel.clamp(0., 1.));
        let [red, green, blue] = channels;
        let value = red.max(green).max(blue);
        let range = value - red.min(green).min(blue);
        let hue = if range == 0. {
            0.
        } else if value == red {
            ((green - blue) / range).rem_euclid(6.)
        } else if value == green {
            (blue - red) / range + 2.
        } else {
            (red - green) / range + 4.
        };
        Self {
            hue: hue / 6.,
            saturation: if value == 0. { 0. } else { range / value },
            value,
        }
    }

    fn color(self) -> Color {
        let channel = |offset: f32| {
            let place = (offset + self.hue * 6.).rem_euclid(6.);
            let share = place.min(4. - place).clamp(0., 1.);
            self.value - self.value * self.saturation * share
        };
        Color {
            red: channel(5.),
            green: channel(3.),
            blue: channel(1.),
            alpha: 1.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// Saturation from left to right, and value from bottom to top.
    Shades,
    Hues,
}

const HUES_HEIGHT: Pixels = px(14.);
const KNOB: Pixels = px(14.);
const CORNER: Pixels = px(8.);
/// What an arrow key moves by.
const KEY_STEP: f32 = 0.02;

/// The color panel of the app, in a window of its own.
struct Panel {
    label: SharedString,
    start: Color,
    hsv: Hsv,
    code: Entity<TextField>,
    colors: mpsc::UnboundedSender<Color>,
    dragged: Option<Part>,
    shades: Rc<Cell<Bounds<Pixels>>>,
    hues: Rc<Cell<Bounds<Pixels>>>,
    shades_focus: FocusHandle,
    hues_focus: FocusHandle,
    _typed: Subscription,
}

impl Panel {
    fn new(
        label: SharedString,
        start: Color,
        colors: mpsc::UnboundedSender<Color>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let start = Color { alpha: 1., ..start };
        let code = cx.new(|cx| {
            let mut field = TextField::new(tr!("Color code"), window, cx).placeholder("#0a84ff");
            field.set_text(&start.to_string(), cx);
            field
        });
        let typed = cx.subscribe(&code, |this, code, event, cx| match event {
            TextFieldEvent::Changed => {
                let color = parse_option_color(code.read(cx).text(cx).trim());
                let color = color.filter(|color| color.alpha >= 1.);
                if let Some(color) = color.filter(|color| *color != this.color()) {
                    this.hsv = Hsv::new(color);
                    this.tell(cx);
                }
            }
            TextFieldEvent::Submitted | TextFieldEvent::Blurred => this.write_code(cx),
            TextFieldEvent::Cancelled => {}
        });
        let shades_focus = cx.focus_handle().tab_stop(true);
        window.focus(&shades_focus, cx);
        Self {
            label,
            start,
            hsv: Hsv::new(start),
            code,
            colors,
            dragged: None,
            shades: Rc::default(),
            hues: Rc::default(),
            shades_focus,
            hues_focus: cx.focus_handle().tab_stop(true),
            _typed: typed,
        }
    }

    /// The color as its code says it, which has whole steps.
    fn color(&self) -> Color {
        let [red, green, blue, _] = self.hsv.color().to_rgba8();
        Color::rgb(u32::from_be_bytes([0, red, green, blue]))
    }

    fn tell(&self, cx: &mut Context<Self>) {
        // Nobody listens any more once another color is chosen.
        self.colors.unbounded_send(self.color()).ok();
        cx.notify();
    }

    fn write_code(&self, cx: &mut Context<Self>) {
        let code = self.color().to_string();
        self.code.update(cx, |field, cx| {
            if field.text(cx) != code {
                field.set_text(&code, cx);
            }
        });
    }

    fn choose(&mut self, hsv: Hsv, cx: &mut Context<Self>) {
        if hsv != self.hsv {
            self.hsv = hsv;
            self.write_code(cx);
            self.tell(cx);
        }
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (part, area) = match self.dragged {
            Some(Part::Shades) => (Part::Shades, self.shades.get()),
            Some(Part::Hues) => (Part::Hues, self.hues.get()),
            None => return,
        };
        let across = ((position.x - area.left()) / area.size.width).clamp(0., 1.);
        let down = ((position.y - area.top()) / area.size.height).clamp(0., 1.);
        let hsv = match part {
            Part::Shades => Hsv {
                saturation: across,
                value: 1. - down,
                ..self.hsv
            },
            Part::Hues => Hsv {
                hue: across,
                ..self.hsv
            },
        };
        self.choose(hsv, cx);
    }

    fn step_shades(&mut self, across: f32, up: f32, cx: &mut Context<Self>) {
        let step = |share: f32, steps: f32| (share + steps * KEY_STEP).clamp(0., 1.);
        let hsv = Hsv {
            saturation: step(self.hsv.saturation, across),
            value: step(self.hsv.value, up),
            ..self.hsv
        };
        self.choose(hsv, cx);
    }

    fn step_hue(&mut self, steps: f32, cx: &mut Context<Self>) {
        let hue = (self.hsv.hue + steps * KEY_STEP).clamp(0., 1.);
        self.choose(Hsv { hue, ..self.hsv }, cx);
    }

    /// Follows the pointer over the whole window once it is pressed on a part.
    fn drag_area(&self, part: Part, cx: &Context<Self>) -> impl IntoElement + use<> {
        let bounds = match part {
            Part::Shades => self.shades.clone(),
            Part::Hues => self.hues.clone(),
        };
        let this = cx.weak_entity();
        let is_dragged = self.dragged == Some(part);
        canvas(
            move |area, _, _| bounds.set(area),
            move |_, (), window, _| {
                if !is_dragged {
                    return;
                }
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            this.update(cx, |this, cx| this.drag_to(event.position, cx))
                                .ok();
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, |this, cx| {
                            this.dragged = None;
                            cx.notify();
                        })
                        .ok();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn press(part: Part) -> impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) {
        move |this, event, _, cx| {
            this.dragged = Some(part);
            this.drag_to(event.position, cx);
            cx.notify();
        }
    }

    fn shades(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let clear = |color: Hsla| color.opacity(0.);
        let layer = || div().absolute().inset_0().rounded(CORNER);
        let shares = tr!(
            "Saturation {saturation}%, brightness {brightness}%",
            saturation = percent(self.hsv.saturation),
            brightness = percent(self.hsv.value)
        );
        div()
            .id("shades")
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .rounded(CORNER)
            .bg(hsla(self.hsv.hue, 1., 0.5, 1.))
            .role(Role::Slider)
            .aria_label(tr!("Saturation and brightness"))
            .aria_value(shares)
            .track_focus(&self.shades_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let (across, up) = match event.keystroke.key.as_str() {
                    "left" => (-1., 0.),
                    "right" => (1., 0.),
                    "up" => (0., 1.),
                    "down" => (0., -1.),
                    _ => return,
                };
                this.step_shades(across, up, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press(Part::Shades)))
            .child(layer().bg(linear_gradient(
                90.,
                linear_color_stop(white(), 0.),
                linear_color_stop(clear(white()), 1.),
            )))
            .child(layer().bg(linear_gradient(
                0.,
                linear_color_stop(black(), 0.),
                linear_color_stop(clear(black()), 1.),
            )))
            .child(self.drag_area(Part::Shades, cx))
            .child(
                knob(crate::hsla(self.color()))
                    .left(relative(self.hsv.saturation))
                    .top(relative(1. - self.hsv.value)),
            )
            .children(focus_ring(&self.shades_focus, CORNER, cx.theme(), window))
    }

    fn hues(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        const PARTS: u8 = 6;
        let radius = HUES_HEIGHT / 2.;
        let parts = (0..PARTS).map(|part| {
            let color = |part: u8| hsla(f32::from(part) / f32::from(PARTS), 1., 0.5, 1.);
            let stretch = div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(color(part), 0.),
                linear_color_stop(color(part + 1), 1.),
            ));
            match part {
                0 => stretch.rounded_l(radius),
                part if part + 1 == PARTS => stretch.rounded_r(radius),
                _ => stretch,
            }
        });
        div()
            .id("hues")
            .key_context(actions::SLIDER)
            .relative()
            .flex()
            .w_full()
            .h(HUES_HEIGHT)
            .role(Role::Slider)
            .aria_label(tr!("Hue"))
            .aria_numeric_value(f64::from(self.hsv.hue * 360.).round())
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(360.)
            .track_focus(&self.hues_focus)
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step_hue(1., cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step_hue(-1., cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press(Part::Hues)))
            .children(parts)
            .child(self.drag_area(Part::Hues, cx))
            .child(
                knob(hsla(self.hsv.hue, 1., 0.5, 1.))
                    .left(relative(self.hsv.hue))
                    .top(relative(0.5)),
            )
            .children(focus_ring(&self.hues_focus, radius, cx.theme(), window))
    }

    /// The color before and the one now, side by side. A press on the first brings it back.
    fn comparison(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let half = || div().h_full().w(rems_from_px(24.));
        let radius = rems_from_px(6.);
        div()
            .flex()
            .flex_none()
            .h(rems_from_px(24.))
            .rounded(radius)
            .border_1()
            .border_color(cx.theme().colors.border)
            .child(
                half()
                    .id("start")
                    .role(Role::Button)
                    .aria_label(tr!("Go back to the first color"))
                    .rounded_l(radius)
                    .bg(crate::hsla(self.start))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choose(Hsv::new(this.start), cx);
                    })),
            )
            .child(half().rounded_r(radius).bg(crate::hsla(self.color())))
    }
}

/// Its middle is at the place that the caller gives.
fn percent(share: f32) -> String {
    format!("{:.0}", share * 100.)
}

fn knob(color: Hsla) -> gpui::Div {
    div()
        .absolute()
        .ml(-KNOB / 2.)
        .mt(-KNOB / 2.)
        .size(KNOB)
        .rounded_full()
        .border_2()
        .border_color(white())
        .bg(color)
        .shadow_sm()
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .bg(theme.colors.background)
            .theme_font(&theme.fonts.ui)
            .text_size(theme.metrics.font_size)
            .text_color(theme.colors.text)
            .key_context(actions::POPUP)
            .on_action(|_: &Cancel, window, _| window.remove_window())
            .child(self.shades(window, cx))
            .child(self.hues(window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(self.comparison(cx))
                    .child(div().flex_1().min_w_0().child(self.code.clone())),
            );
        set_rem_size(window, cx);
        window_frame(
            self.label.clone(),
            content,
            |window, _| window.remove_window(),
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_stays_the_same_through_hue_saturation_and_value() {
        for code in [
            0x000000, 0xffffff, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0x87a878, 0xef476f,
            0x0a84ff, 0xdda23b, 0x010203,
        ] {
            let color = Color::rgb(code);
            assert_eq!(Hsv::new(color).color().to_rgba8(), color.to_rgba8());
        }
    }
}
