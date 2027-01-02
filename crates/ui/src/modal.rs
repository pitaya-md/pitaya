use std::{any::TypeId, rc::Rc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyView, App, Context, DismissEvent, Entity, EntityId, FocusHandle,
    InteractiveElement, IntoElement, ManagedView, ParentElement, Pixels, Render, Role,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Window, black,
    div, prelude::FluentBuilder, px, relative,
};
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::{ActiveTheme, Cancel, ControlStyle, FocusNext, FocusPrevious, actions, rems_from_px};

/// What a dialog with content of the app is for. A question is an [`Alert`](crate::Alert).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    Dialog,
    /// The command palette and what looks like it, near the top of the window. Nothing is lost when it
    /// goes, so another dialog takes its place.
    Command,
    /// It covers the window and draws its own backdrop and frame, as the dialogs of plugins do.
    Bare,
}

pub(crate) struct Styles {
    dialog: ControlStyle,
    command: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        Self {
            dialog: ControlStyle::new(surface(theme)).hook(Hook::Dialog, theme),
            command: ControlStyle::new(surface(theme)).hook(Hook::CommandSurface, theme),
        }
    }

    fn get(&self, kind: ModalKind) -> &ControlStyle {
        match kind {
            ModalKind::Dialog | ModalKind::Bare => &self.dialog,
            ModalKind::Command => &self.command,
        }
    }
}

/// The corners of a dialog. It does not cut its content, so what fills it to the edge needs them.
pub fn dialog_radius(theme: &ActiveTheme) -> Pixels {
    theme.metrics.radius + px(6.0)
}

/// What a dialog lies on.
pub(crate) fn surface(theme: &ActiveTheme) -> StyleRefinement {
    let colors = &theme.colors;
    StyleRefinement::default()
        .rounded(dialog_radius(theme))
        .border_1()
        .border_color(colors.modal_border)
        .bg(colors.modal)
        .text_color(colors.text)
        .shadow(theme.elevations.modal.clone())
}

type MayLeave = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

struct Modal {
    kind: ModalKind,
    label: SharedString,
    view: AnyView,
    /// Everything in the dialog, while its view may start in one field.
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    /// Answers whether the person may leave the dialog now.
    may_leave: Option<MayLeave>,
    _dismiss: Subscription,
}

/// The dialogs of a window. Its root view holds one and draws it last.
///
/// The focus stays inside the topmost dialog, also when the control that has it goes away, and goes
/// back to where it was when that closes.
#[derive(Default)]
pub struct ModalLayer {
    modals: Vec<Modal>,
    focus_lost: Option<Subscription>,
}

/// How much of the window stays free above a [command](ModalKind::Command) and below it.
const COMMAND_MARGIN: f32 = 0.12;

/// The most height that a [command](ModalKind::Command) gets in this window.
pub fn command_height(window: &Window) -> Pixels {
    window.viewport_size().height * (1.0 - 2.0 * COMMAND_MARGIN)
}

const FADE_IN: Duration = Duration::from_millis(150);

impl ModalLayer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a dialog that `label` names to assistive technology.
    ///
    /// It takes the place of an open [command](ModalKind::Command). The same command closes instead,
    /// so that its shortcut opens and closes it. On every other dialog it lies on top.
    pub fn open<V: ManagedView>(
        &mut self,
        kind: ModalKind,
        label: impl Into<SharedString>,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = label.into();
        if kind == ModalKind::Command && self.is_showing::<V>(&label) {
            return self.dismiss(window, cx);
        }
        let replaced = self
            .modals
            .pop_if(|topmost| topmost.kind == ModalKind::Command);
        let previous_focus = match replaced {
            Some(command) => command.previous_focus,
            None => window.focused(cx),
        };
        let focus = view.read(cx).focus_handle(cx);
        let id = view.entity_id();
        let dismiss = cx.subscribe_in(
            &view,
            window,
            move |this, _, _: &DismissEvent, window, cx| {
                this.close(|modal| modal.view.entity_id() == id, window, cx);
            },
        );
        self.focus_lost
            .get_or_insert_with(|| cx.on_focus_lost(window, Self::take_focus_back));
        window.focus(&focus, cx);
        self.modals.push(Modal {
            kind,
            label,
            view: view.into(),
            focus: cx.focus_handle(),
            previous_focus,
            may_leave: None,
            _dismiss: dismiss,
        });
        cx.notify();
    }

    /// Asks before Escape or a press beside the topmost dialog closes it, so that the dialog can say
    /// what would be lost. A dialog that dismisses itself always closes.
    pub fn ask_before_leaving(
        &mut self,
        may_leave: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) {
        if let Some(topmost) = self.modals.last_mut() {
            topmost.may_leave = Some(Rc::new(may_leave));
        }
    }

    pub fn is_open(&self) -> bool {
        !self.modals.is_empty()
    }

    /// Whether the topmost dialog is a `V` with this label.
    pub fn is_showing<V: 'static>(&self, label: &str) -> bool {
        self.modals.last().is_some_and(|topmost| {
            topmost.label == label && topmost.view.entity_type() == TypeId::of::<V>()
        })
    }

    /// The open [command](ModalKind::Command), unless it lies on another dialog.
    pub fn only_command(&self) -> Option<EntityId> {
        match &self.modals[..] {
            [only] if only.kind == ModalKind::Command => Some(only.view.entity_id()),
            _ => None,
        }
    }

    /// Closes the topmost dialog.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(topmost) = self.modals.last() else {
            return;
        };
        let may_leave = topmost.may_leave.clone();
        let topmost = topmost.view.entity_id();
        if may_leave.is_some_and(|may_leave| !may_leave(window, cx)) {
            return;
        }
        self.close(|modal| modal.view.entity_id() == topmost, window, cx);
    }

    fn close(
        &mut self,
        is_closing: impl Fn(&Modal) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.modals.iter().rposition(is_closing) else {
            return;
        };
        let modal = self.modals.remove(index);
        if modal.focus.contains_focused(window, cx)
            && let Some(previous) = &modal.previous_focus
        {
            window.focus(previous, cx);
        }
        cx.notify();
    }

    fn take_focus_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.modals.last() {
            window.focus(&modal.focus, cx);
        }
    }

    fn move_focus(&self, step: fn(&mut Window, &mut App), window: &mut Window, cx: &mut App) {
        if let Some(modal) = self.modals.last() {
            keep_focus(&modal.focus, step, window, cx);
        }
    }
}

/// Moves the focus with `step` until it is inside `dialog` again.
pub(crate) fn keep_focus(
    dialog: &FocusHandle,
    step: fn(&mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) {
    let mut first_visited = None;
    loop {
        step(window, cx);
        if dialog.contains_focused(window, cx) {
            return;
        }
        let visited = window.focused(cx);
        if visited.is_none() || visited == first_visited {
            window.focus(dialog, cx);
            return;
        }
        first_visited = first_visited.or(visited);
    }
}

impl Render for ModalLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let styles = cx.styles();
        let modals: Vec<_> = self
            .modals
            .iter()
            .enumerate()
            .map(|(index, modal)| {
                let kind = modal.kind;
                let scrim = div()
                    .id(("modal", modal.view.entity_id()))
                    .track_focus(&modal.focus)
                    .key_context(actions::MODAL)
                    .on_action(cx.listener(|this, _: &Cancel, window, cx| this.dismiss(window, cx)))
                    .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                        this.move_focus(Window::focus_next, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                        this.move_focus(Window::focus_prev, window, cx);
                    }))
                    .occlude()
                    .absolute()
                    .inset_0();
                if kind == ModalKind::Bare {
                    let page = div().id("page").size_full().role(Role::Dialog);
                    let page = page.aria_label(modal.label.clone());
                    return scrim
                        .child(page.child(modal.view.clone()))
                        .into_any_element();
                }
                let surface = styles
                    .modal
                    .get(kind)
                    .apply_rest(div().id("surface"))
                    .role(Role::Dialog)
                    .aria_label(modal.label.clone())
                    .occlude()
                    .flex()
                    .flex_col()
                    .min_w(rems_from_px(320.0))
                    .max_w(relative(0.9))
                    .map(|surface| match kind {
                        ModalKind::Command => surface.max_h(command_height(window)),
                        ModalKind::Dialog | ModalKind::Bare => surface.max_h(relative(0.85)),
                    })
                    .overflow_x_hidden()
                    .overflow_y_scroll()
                    .child(modal.view.clone());
                scrim
                    .flex()
                    .justify_center()
                    .bg(black().opacity(match (kind, index) {
                        (ModalKind::Command, _) => 0.06,
                        (_, 0) => 0.28,
                        _ => 0.12,
                    }))
                    .map(|scrim| match kind {
                        ModalKind::Command => scrim
                            .items_start()
                            .pt(window.viewport_size().height * COMMAND_MARGIN),
                        ModalKind::Dialog | ModalKind::Bare => scrim.items_center(),
                    })
                    .on_any_mouse_down(cx.listener(|this, _, window, cx| this.dismiss(window, cx)))
                    .child(surface.on_any_mouse_down(|_, _, cx| cx.stop_propagation()))
                    .with_animation("fade-in", Animation::new(FADE_IN), |scrim, progress| {
                        scrim.opacity(progress)
                    })
                    .into_any_element()
            })
            .collect();
        let layer = div().children(modals);
        if self.is_open() {
            layer.absolute().inset_0()
        } else {
            layer
        }
    }
}
