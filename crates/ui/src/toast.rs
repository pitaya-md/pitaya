use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, Rems, Render, Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    Task, Window, canvas, div, prelude::FluentBuilder, px, relative,
};
use language::tr;
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::toast_stack::{Motion, places};
use crate::{
    ActiveTheme, Button, ButtonVariant, ControlSize, ControlStyle, Icon, IconName, ThemeContext,
    Tone, rems_from_px, spoken,
};

pub(crate) struct Styles(ControlStyle);

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let surface = StyleRefinement::default()
            .rounded(theme.metrics.radius)
            .border_1()
            .border_color(colors.menu_border)
            .bg(colors.menu)
            .text_color(colors.text)
            .shadow(theme.elevations.menu.clone());
        Self(ControlStyle::new(surface).hook(Hook::PopupSurface, theme))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    /// Stays until the user dismisses it.
    Error,
}

type ToastHandler = Rc<dyn Fn(&mut Window, &mut App)>;

struct ToastAction {
    label: SharedString,
    handler: ToastHandler,
}

/// A message about something that just happened inside the window.
pub struct Toast {
    kind: ToastKind,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<ToastAction>,
    waits: bool,
}

impl Toast {
    pub fn new(kind: ToastKind, title: impl Into<SharedString>) -> Self {
        Self {
            kind,
            title: title.into(),
            description: None,
            action: None,
            waits: false,
        }
    }

    fn words(&self) -> SharedString {
        match &self.description {
            Some(description) => format!("{}. {description}", self.title).into(),
            None => self.title.clone(),
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Stays until the user answers or dismisses it, as an error does.
    pub fn until_dismissed(mut self) -> Self {
        self.waits = true;
        self
    }

    /// Offers one answer, such as undoing what happened. It also dismisses the toast.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some(ToastAction {
            label: label.into(),
            handler: Rc::new(handler),
        });
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastId(usize);

struct ShownToast {
    id: ToastId,
    toast: Toast,
    /// Dismisses the toast in time. `None` while the mouse is over the stack, and for one that waits.
    expiry: Option<Task<()>>,
    /// The height of its content, once it was laid out.
    height: Option<Pixels>,
    /// `None` until it has a height.
    motion: Option<Motion>,
}

/// The toasts of a window, in its corner. Its root view holds one and draws it last.
///
/// They lie on each other with the newest in front, and spread out while the mouse is over them.
#[derive(Default)]
pub struct ToastLayer {
    /// The newest is the last one.
    toasts: Vec<ShownToast>,
    /// On their way out of the window.
    leaving: Vec<ShownToast>,
    is_hovered: bool,
    /// What only a screen reader gets.
    spoken: Vec<(ToastId, SharedString)>,
    next_id: usize,
}

const TIME_SHOWN: Duration = Duration::from_secs(5);
const WIDTH: f32 = 300.0;
/// From the stack to the sides of the window.
const MARGIN: f32 = 12.0;
/// From the stack to the bottom of the window, which leaves the status bar in sight.
const BOTTOM: f32 = 32.0;
const GAP: f32 = 8.0;
/// Centers the first line on the buttons beside it.
const LINE_INSET: Rems = rems_from_px(3.0);

impl ToastLayer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Has a screen reader say `words`. Nothing shows.
    pub fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        let id = self.new_id();
        self.spoken.push((id, words.into()));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_SHOWN).await;
            this.update(cx, |this, cx| {
                this.spoken.retain(|(spoken, _)| *spoken != id);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn new_id(&mut self) -> ToastId {
        let id = ToastId(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn show(&mut self, toast: Toast, cx: &mut Context<Self>) -> ToastId {
        let id = self.new_id();
        self.toasts.push(ShownToast {
            id,
            toast,
            expiry: None,
            height: None,
            motion: None,
        });
        self.start_expiry(id, cx);
        cx.notify();
        id
    }

    pub fn dismiss(&mut self, id: ToastId, cx: &mut Context<Self>) {
        let Some(index) = self.toasts.iter().position(|shown| shown.id == id) else {
            return;
        };
        let mut gone = self.toasts.remove(index);
        gone.expiry = None;
        if let Some(motion) = gone.motion.as_mut().filter(|_| !cx.reduce_motion()) {
            let now = cx.background_executor().now();
            motion.turn(motion.place(now).outside(), now);
            self.leaving.push(gone);
        }
        // The stack does not hear of the mouse any more once it is gone.
        self.is_hovered &= !self.toasts.is_empty();
        cx.notify();
    }

    fn start_expiry(&mut self, id: ToastId, cx: &mut Context<Self>) {
        if self.is_hovered {
            return;
        }
        let Some(shown) = self.toasts.iter_mut().find(|shown| shown.id == id) else {
            return;
        };
        if shown.toast.waits || shown.toast.kind == ToastKind::Error {
            return;
        }
        shown.expiry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_SHOWN).await;
            this.update(cx, |this, cx| this.dismiss(id, cx)).ok();
        }));
    }

    fn hover(&mut self, is_hovered: bool, cx: &mut Context<Self>) {
        self.is_hovered = is_hovered && !self.toasts.is_empty();
        let ids: Vec<_> = self.toasts.iter().map(|shown| shown.id).collect();
        for id in ids {
            self.start_expiry(id, cx);
        }
        if self.is_hovered {
            for shown in &mut self.toasts {
                shown.expiry = None;
            }
        }
        cx.notify();
    }

    fn measured(&mut self, id: ToastId, height: Pixels, cx: &mut Context<Self>) {
        let shown = self.toasts.iter_mut().find(|shown| shown.id == id);
        if let Some(shown) = shown.filter(|shown| shown.height != Some(height)) {
            shown.height = Some(height);
            cx.notify();
        }
    }

    /// Sends the toasts to their places, and returns the height of the stack.
    fn arrange(&mut self, now: Instant, window: &Window, cx: &App) -> Pixels {
        let laid_out = self.toasts.iter_mut().rev();
        let mut laid_out: Vec<_> = laid_out
            .filter_map(|shown| Some((shown.height?, &mut shown.motion)))
            .collect();
        let heights: Vec<_> = laid_out.iter().map(|(height, _)| *height).collect();
        let gap = rems_from_px(GAP).to_pixels(window.rem_size());
        let places = places(&heights, gap, self.is_hovered);
        let tops = places.iter().filter(|place| place.opacity > 0.0);
        let top = tops.map(|place| place.bottom + place.height);
        let height = top.fold(px(0.0), Pixels::max);
        for ((_, motion), place) in laid_out.iter_mut().zip(places) {
            match motion {
                Some(motion) if !cx.reduce_motion() => motion.turn(place, now),
                Some(_) => **motion = Some(Motion::new(place, place, now)),
                None if cx.reduce_motion() => **motion = Some(Motion::new(place, place, now)),
                None => **motion = Some(Motion::new(place.outside(), place, now)),
            }
        }
        self.leaving.retain(|gone| {
            gone.motion
                .as_ref()
                .is_some_and(|motion| !motion.is_over(now))
        });
        height
    }

    fn render_toast(
        &self,
        shown: &ShownToast,
        now: Instant,
        width: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = shown.id;
        let toast = &shown.toast;
        let theme = cx.theme();
        let place = shown.motion.as_ref().map(|motion| motion.place(now));
        let role = match toast.kind {
            ToastKind::Info | ToastKind::Success => Role::Status,
            ToastKind::Warning | ToastKind::Error => Role::Alert,
        };
        let content_opacity = place.map_or(0.0, |place| place.content_opacity);
        let has_content = shown.height.is_none() || content_opacity > 0.0;
        let surface = cx.styles().toast.0.apply_rest(div().id(("toast", id.0)));
        let (scale, height) = place.map_or((1.0, px(0.0)), |place| (place.scale, place.height));
        surface
            .debug_selector(|| "toast".into())
            .role(role)
            .aria_label(toast.title.clone())
            .when_some(toast.description.clone(), |element, description| {
                element.aria_description(description)
            })
            .absolute()
            .bottom(place.map_or(px(0.0), |place| place.bottom))
            .left(width * ((1.0 - scale) / 2.0))
            .w(width * scale)
            .h(height)
            .opacity(place.map_or(0.0, |place| place.opacity))
            .overflow_hidden()
            .child(spoken("words", toast.words()))
            .when(has_content, |surface| {
                let content = self.render_content(shown, theme, cx);
                surface.child(content.w(width).opacity(content_opacity))
            })
            .into_any_element()
    }

    fn render_content(&self, shown: &ShownToast, theme: &ActiveTheme, cx: &Context<Self>) -> Div {
        let id = shown.id;
        let toast = &shown.toast;
        let (icon, tone) = match toast.kind {
            ToastKind::Info => (IconName::CircleInfo, Tone::Muted),
            ToastKind::Success => (IconName::CircleCheck, Tone::Success),
            ToastKind::Warning => (IconName::TriangleWarning, Tone::Warning),
            ToastKind::Error => (IconName::CircleWarning, Tone::Error),
        };
        // While one fades behind another, a click is for the one in front.
        let target = shown.motion.as_ref().map(Motion::target);
        let is_live =
            target.is_some_and(|place| place.content_opacity > 0.0 && place.bottom >= px(0.0));
        let action = toast.action.as_ref().map(|action| {
            let handler = action.handler.clone();
            let button = Button::new("action", action.label.clone())
                .variant(ButtonVariant::Outline)
                .size(ControlSize::Mini)
                .when(is_live, |button| {
                    button.on_click(cx.listener(move |this, _, window, cx| {
                        this.dismiss(id, cx);
                        handler(window, cx);
                    }))
                });
            div()
                .debug_selector(|| "toast.action".into())
                .flex_none()
                .child(button)
        });
        let layer = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                // A view cannot ask for another frame while it is drawn.
                cx.defer(move |cx| {
                    let height = bounds.size.height;
                    layer
                        .update(cx, |layer, cx| layer.measured(id, height, cx))
                        .ok();
                });
            },
            |_, (), _, _| {},
        );
        let description = toast.description.clone().map(|description| {
            div()
                .text_size(theme.metrics.font_size - px(1.0))
                .line_height(relative(1.4))
                .text_color(theme.colors.text_muted)
                .child(description)
        });
        let (action_below, action_beside) = match description {
            Some(_) => (action, None),
            None => (None, action),
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .py(rems_from_px(6.0))
            .pl(rems_from_px(10.0))
            .pr(rems_from_px(6.0))
            .flex()
            .items_start()
            .gap(rems_from_px(8.0))
            .child(measure.absolute().inset_0())
            .child(
                div()
                    .py(LINE_INSET)
                    .child(Icon::new(icon).color(tone.color(theme))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .py(LINE_INSET)
                    .gap(rems_from_px(2.0))
                    .child(
                        div()
                            .line_height(relative(1.4))
                            .font_weight(FontWeight::MEDIUM)
                            .child(toast.title.clone()),
                    )
                    .children(description)
                    .children(action_below.map(|action| action.self_start().mt(rems_from_px(4.0)))),
            )
            .children(action_beside)
            .child(
                Button::icon_only("dismiss", IconName::Close, tr!("Dismiss"))
                    .size(ControlSize::Mini)
                    .when(is_live, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx)))
                    }),
            )
    }
}

impl Render for ToastLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let height = self.arrange(now, window, cx);
        let shown = self.leaving.iter().chain(&self.toasts);
        let mut motions = shown.filter_map(|shown| shown.motion.as_ref());
        if motions.any(|motion| !motion.is_over(now)) {
            window.request_animation_frame();
        }
        let rem = window.rem_size();
        let margin = rems_from_px(MARGIN).to_pixels(rem);
        let room = window.viewport_size().width - margin * 2.0;
        let width = rems_from_px(WIDTH).to_pixels(rem).min(room);
        let toasts = self.leaving.iter().chain(&self.toasts);
        let toasts: Vec<_> = toasts
            .map(|shown| self.render_toast(shown, now, width, cx))
            .collect();
        let words = self.spoken.iter();
        let words = words.map(|(id, words)| spoken(("spoken", id.0), words.clone()));
        div()
            .absolute()
            .bottom(rems_from_px(BOTTOM))
            .right(margin)
            .child(
                div()
                    .id("toasts")
                    .relative()
                    .w(width)
                    .h(height)
                    .when(!self.toasts.is_empty(), |stack| {
                        stack
                            .occlude()
                            .on_hover(cx.listener(|this, is_hovered, _, cx| {
                                this.hover(*is_hovered, cx);
                            }))
                    })
                    .children(toasts),
            )
            .children(words.collect::<Vec<_>>())
    }
}
