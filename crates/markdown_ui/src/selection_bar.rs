//! The bar with formatting at the selected text.

use crate::{
    actions::*,
    over_text::{WINDOW_MARGIN, over_text},
};
use editor::{Editor, Selection};
use gpui::{
    Action, Anchor, AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};
use language::{Language, Text, tr};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Menu, MenuItem, Popover, Separator, ThemeContext,
    menu_surface, rems_from_px,
};

const HEIGHT: Pixels = px(36.);
/// The space between the bar and the selected text.
const GAP: Pixels = px(8.);

/// A command of the bar: its name, its icon and what it does.
type Entry = (Text, IconName, fn() -> Box<dyn Action>);

macro_rules! entries {
    ($($label:expr, $icon:ident, $action:ident;)*) => {
        &[$(($label, IconName::$icon, || Box::new($action)),)*]
    };
}

const TURN_INTO: &[Entry] = entries! {
    tr!("Text"), Text, TurnIntoText;
    tr!("Heading 1"), Heading, ToggleHeading1;
    tr!("Heading 2"), Heading, ToggleHeading2;
    tr!("Heading 3"), Heading, ToggleHeading3;
    tr!("Bulleted List"), ListUnordered, ToggleBulletedList;
    tr!("Numbered List"), ListOrdered, ToggleNumberedList;
    tr!("Task List"), ListChecklist, ToggleTask;
    tr!("Quote"), Blockquote, ToggleQuote;
};
const INLINE: &[Entry] = entries! {
    tr!("Bold"), Bold, ToggleStrong;
    tr!("Italic"), Italic, ToggleEmphasis;
    tr!("Inline Formula"), Function, ToggleMath;
    tr!("Link"), Link, ToggleLink;
};
const BLOCK: &[Entry] = entries! {
    tr!("Task List"), ListChecklist, ToggleTask;
    tr!("Quote"), Blockquote, ToggleQuote;
};
const MORE: &[Entry] = entries! {
    tr!("Strikethrough"), Strikethrough, ToggleStrikethrough;
    tr!("Highlight"), Highlighter, ToggleHighlight;
    tr!("Inline Code"), Code, ToggleCode;
    tr!("Code Block"), CodeBlock, InsertCodeBlock;
    tr!("Formula Block"), Variable, InsertMathBlock;
    tr!("Callout"), ChatQuote, InsertCallout;
    tr!("Image"), Image, InsertImage;
    tr!("Table"), Table, InsertTable;
};

pub(crate) struct SelectionBar {
    editor: Entity<Editor>,
    is_on: bool,
    /// The selection that the bar was closed for with Escape.
    dismissed: Option<Selection>,
    /// Has the focus while a menu of the bar that the app draws is open.
    focus: FocusHandle,
}

impl SelectionBar {
    pub fn new(editor: Entity<Editor>, cx: &mut Context<Self>) -> Self {
        Self {
            editor,
            is_on: false,
            dismissed: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn set_on(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.is_on = is_on;
        cx.notify();
    }

    /// The selected text, while the bar belongs to it.
    fn selection(&self, window: &Window, cx: &App) -> Option<Selection> {
        if !self.is_on {
            return None;
        }
        let editor = self.editor.read(cx);
        let mut selections = editor.selections().iter();
        let selection = selections
            .next()
            .filter(|selection| !selection.is_caret())?;
        let has_focus =
            editor.focus_handle(cx).is_focused(window) || self.focus.contains_focused(window, cx);
        let shows = selections.next().is_none()
            && has_focus
            && editor.accepts_typing()
            && !editor.is_selecting_with_pointer()
            && self.dismissed != Some(selection);
        shows.then_some(selection)
    }

    pub fn shows(&self, window: &Window, cx: &App) -> bool {
        self.selection(window, cx).is_some()
    }

    pub fn dismiss(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(selection) = self.selection(window, cx) {
            self.dismissed = Some(selection);
            cx.notify();
        }
    }

    /// The bar, placed over the selected text, or under it when there is no room.
    pub fn layer(bar: &Entity<Self>, covered_top: Pixels) -> impl IntoElement + use<> {
        let bar = bar.clone();
        over_text(move |window, cx| Self::place(&bar, covered_top, window, cx))
    }

    fn place(
        bar: &Entity<Self>,
        covered_top: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let this = bar.read(cx);
        let selection = this.selection(window, cx)?;
        let editor = this.editor.read(cx);
        let mut view = editor.bounds()?;
        view.size.height -= covered_top;
        view.origin.y += covered_top;
        let mut rows = editor.selected_bounds(selection.range());
        rows.retain(|row| row.bottom() > view.top() && row.top() < view.bottom());
        let (anchor, position) = place_beside(&rows, view, cx.theme().metrics.scaled(HEIGHT))?;
        let place = anchored()
            .anchor(anchor)
            .position(position)
            .snap_to_window_with_margin(WINDOW_MARGIN);
        Some(
            deferred(place.child(bar.clone()))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

/// Over the first of the selected rows or under the last, and else at the top of the view.
fn place_beside(
    rows: &[Bounds<Pixels>],
    view: Bounds<Pixels>,
    height: Pixels,
) -> Option<(Anchor, Point<Pixels>)> {
    let (first, last) = (rows.first()?, rows.last()?);
    let needed = height + GAP;
    Some(if first.top() - needed >= view.top() {
        let place = point(first.center().x, first.top() - GAP);
        (Anchor::BottomCenter, place)
    } else if last.bottom() + needed <= view.bottom() {
        let place = point(last.center().x, last.bottom() + GAP);
        (Anchor::TopCenter, place)
    } else {
        (Anchor::TopCenter, point(first.center().x, view.top() + GAP))
    })
}

fn button((label, icon, action): &Entry) -> impl IntoElement {
    let selector = format!("format {label}");
    div().debug_selector(move || selector).child(
        Button::icon_only(label.in_language(Language::English), *icon, *label).action(action()),
    )
}

fn menu(trigger: Button, entries: &'static [Entry]) -> Popover {
    let build = |menu: Menu, (label, icon, action): &Entry| {
        menu.item(MenuItem::action(*label, action()).icon(*icon))
    };
    Popover::menu(trigger, move |menu, _, _| entries.iter().fold(menu, build))
}

fn separator() -> Div {
    div()
        .h(rems_from_px(16.))
        .mx(rems_from_px(3.))
        .child(Separator::vertical())
}

impl Render for SelectionBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let turn_into = Button::new("turn-into", tr!("Text"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small);
        let more = Button::icon_only("more", IconName::MoreHorizontal, tr!("More"));
        menu_surface(div().id("selection-bar"), cx)
            .debug_selector(|| "selection-bar".to_owned())
            .track_focus(&self.focus)
            .role(Role::Toolbar)
            .aria_label(tr!("Format selection"))
            .occlude()
            // The focus stays in the text, which the commands are for.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .flex()
            .items_center()
            .gap(rems_from_px(1.))
            .h(cx.theme().metrics.scaled(HEIGHT))
            .child(menu(turn_into, TURN_INTO))
            .child(separator())
            .children(INLINE.iter().map(button))
            .child(separator())
            .children(BLOCK.iter().map(button))
            .child(menu(more, MORE))
    }
}
