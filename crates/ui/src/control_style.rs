use gpui::{
    BoxShadow, Div, Hsla, InteractiveElement, Pixels, Refineable, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, px,
};
use theme::Hook;

use crate::control::over;
use crate::hook_style::Gradients;
use crate::visible::{Ground, ground, ring_on, rings_on, stands_out};
use crate::{ActiveTheme, HookRefinement};

/// How much black or white the selected row has at least over the color of the others.
const SELECTED: f32 = 0.1;
const RING_WIDTH: Pixels = px(2.0);

/// How an element looks at rest and while the user points at it, focuses it or presses it.
#[derive(Clone, Debug, Default)]
pub struct ControlStyle {
    rest: StyleRefinement,
    hover: StyleRefinement,
    active: StyleRefinement,
    focus: StyleRefinement,
    focus_ring: StyleRefinement,
    /// Of the backgrounds that are not one color.
    gradients: Gradients,
}

/// How much of the color of the text the line around the selected row has.
const OUTLINE: f32 = 0.5;

impl ControlStyle {
    pub fn new(rest: StyleRefinement) -> Self {
        Self {
            rest,
            ..Self::default()
        }
    }

    pub fn hover(mut self, hover: StyleRefinement) -> Self {
        self.hover = hover;
        self
    }

    pub fn active(mut self, active: StyleRefinement) -> Self {
        self.active = active;
        self
    }

    /// Puts what the theme sets on `hook` over the component's own style. As in a browser, that
    /// holds in every state: a background that the theme sets at rest also replaces the
    /// component's hover background.
    pub fn hook(mut self, hook: Hook, theme: &ActiveTheme) -> Self {
        if let Some(refinement) = theme.hook(hook) {
            self.refine(refinement);
        }
        self
    }

    /// As [`hook`](Self::hook), for a control that no theme may hide.
    pub(crate) fn hook_within_reach(mut self, hook: Hook, theme: &ActiveTheme) -> Self {
        if let Some(refinement) = theme.hook(hook) {
            self.refine(&refinement.clone().within_reach());
        }
        self
    }

    /// As [`hook`](Self::hook), for the selected one of several rows, which looks different from
    /// `others` whatever the theme sets.
    pub(crate) fn selected_hook(
        mut self,
        hook: Hook,
        others: &ControlStyle,
        theme: &ActiveTheme,
    ) -> Self {
        let own = self.rest.background.clone();
        self = self.hook(hook, theme);
        if self.is_apart_from(others, theme) {
            return self;
        }
        let hidden = std::mem::replace(&mut self.rest.background, own);
        for style in [&mut self.hover, &mut self.active, &mut self.focus] {
            if style.background == hidden {
                style.background = None;
            }
        }
        self.apart_from(others, theme)
    }

    fn is_apart_from(&self, others: &ControlStyle, theme: &ActiveTheme) -> bool {
        let page = [theme.colors.background; 5];
        stands_out(
            (&self.rest, self.ground(page)),
            (&others.rest, others.ground(page)),
        )
    }

    fn ground(&self, page: Ground) -> Ground {
        ground(&self.rest, self.gradients.rest, page)
    }

    /// For the selected one of several rows, with a background of its own when the colors of the
    /// theme do not tell it from `others`.
    pub(crate) fn apart_from(mut self, others: &ControlStyle, theme: &ActiveTheme) -> Self {
        if !self.is_apart_from(others, theme) {
            let [_, _, behind, ..] = others.ground([theme.colors.background; 5]);
            let ink = ring_on(gpui::transparent_black(), behind);
            self.rest = self.rest.bg(over(behind, ink.opacity(SELECTED)));
        }
        self
    }

    /// For the selected row of the sidebar. A picture behind it can have any shades, also that of the
    /// row, and only text is known to be seen on all of it.
    pub(crate) fn outlined_on_picture(mut self, theme: &ActiveTheme) -> Self {
        let mut places = [Hook::AppShell, Hook::AppSidebar].into_iter();
        if places.any(|place| theme.source().picture(place).is_some()) {
            let line = focus_ring(theme.colors.text.opacity(OUTLINE), px(1.));
            self.rest.box_shadow.get_or_insert_default().push(line);
        }
        self
    }

    fn refine(&mut self, refinement: &HookRefinement) {
        let own = &mut self.gradients;
        let gradients = refinement.gradients;
        for (own, gradient, style) in [
            (&mut own.rest, gradients.rest, &refinement.rest),
            (&mut own.focus, gradients.focus, &refinement.focus),
        ] {
            if style.background.is_some() {
                *own = gradient;
            }
        }
        self.rest.refine(&refinement.rest);
        self.hover.refine(&refinement.hover);
        self.active.refine(&refinement.active);
        self.focus.refine(&refinement.focus);
    }

    /// Adds the ring that shows where the keyboard is. It comes on top of the shadows that the
    /// element already has, so that no theme can hide it by setting one, and it has another color
    /// where the element's background has that of the ring.
    pub fn focus_ring(mut self, theme: &ActiveTheme) -> Self {
        let shadows = self.focus.box_shadow.as_ref();
        let mut shadows = shadows
            .or(self.rest.box_shadow.as_ref())
            .cloned()
            .unwrap_or_default();
        let page = self.ground([theme.colors.background; 5]);
        let ground = ground(&self.focus, self.gradients.focus, page);
        let rings = rings_on(theme.colors.border_focus, &ground);
        for (index, ring) in rings.iter().enumerate().rev() {
            shadows.push(focus_ring(*ring, RING_WIDTH * (index + 1) as f32));
        }
        self.focus_ring = StyleRefinement::default().shadow(shadows);
        self
    }

    pub fn rest(&self) -> &StyleRefinement {
        &self.rest
    }

    /// What the pointer adds, for an element that reacts to the pointer on another one.
    pub(crate) fn hovered(&self) -> &StyleRefinement {
        &self.hover
    }

    /// Styles an element that reacts to the user.
    pub fn apply(&self, element: Stateful<Div>, window: &Window) -> Stateful<Div> {
        // GPUI lets the shadow of an element under the pointer replace the ring.
        let is_ring_visible = window.last_input_was_keyboard();
        let pointed = |style: &StyleRefinement| {
            let mut style = style.clone();
            style.box_shadow = style.box_shadow.filter(|_| !is_ring_visible);
            style
        };
        self.apply_rest(element)
            .hover(|_| pointed(&self.hover))
            .active(|_| pointed(&self.active))
            .focus(|_| self.focus.clone())
            .focus_visible(|_| self.focus_ring.clone())
    }

    /// Styles an element that only shows something, or that is disabled.
    pub fn apply_rest<E: Styled>(&self, mut element: E) -> E {
        element.style().refine(&self.rest);
        element
    }

    /// Shows the ring on an element while something else holds the focus for it.
    pub fn apply_focus_ring<E: Styled>(&self, mut element: E) -> E {
        element.style().refine(&self.focus_ring);
        element
    }
}

/// A thin line at the edge of an element, which takes no room.
pub(crate) fn edge(color: Hsla) -> BoxShadow {
    focus_ring(color, px(1.0))
}

/// The ring is inside the element, because GPUI also paints an outer shadow under elements that are
/// transparent.
fn focus_ring(color: Hsla, width: Pixels) -> BoxShadow {
    BoxShadow::new(px(0.0), px(0.0), color)
        .spread_radius(width)
        .inset()
}
