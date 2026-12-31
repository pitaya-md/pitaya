use crate::{mouse::Drag, selection::Selections, view::Editor};
use gpui::{App, Bounds, Context, Modifiers, Pixels, Point, point};
use std::{ops::Range, rc::Rc};

type FindLink = dyn Fn(usize, &App) -> Option<ClickableLink>;
type Open = dyn Fn(usize, &Modifiers, &mut App);

/// Text that opens when it is clicked with the command key held, or the control key outside of
/// macOS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClickableLink {
    pub range: Range<usize>,
    /// Whether a plain click opens it too, while its syntax is hidden.
    pub opens_on_click: bool,
}

pub(crate) struct Links {
    find: Box<FindLink>,
    open: Box<Open>,
}

impl Links {
    pub fn open(&self, offset: usize, modifiers: &Modifiers, cx: &mut App) {
        (self.open)(offset, modifiers, cx);
    }
}

impl Editor {
    /// Makes text open on a click with the command key held, or the control key outside of macOS.
    /// In the reading view a plain click opens it. `find` gives the link that the character at an
    /// offset is part of, and `open` gets the offset that was clicked. `find` is asked while the
    /// editor is updated, so it may not read the editor.
    pub fn on_link_click(
        &mut self,
        find: impl Fn(usize, &App) -> Option<ClickableLink> + 'static,
        open: impl Fn(usize, &Modifiers, &mut App) + 'static,
    ) {
        self.links = Some(Rc::new(Links {
            find: Box::new(find),
            open: Box::new(open),
        }));
    }

    /// The character that is drawn under a point in the window.
    pub fn character_at(&self, position: Point<Pixels>) -> Option<Range<usize>> {
        let frame = self.frame.as_ref()?;
        if !frame.bounds.contains(&position) {
            return None;
        }
        let position = position - frame.origin;
        let line = frame
            .lines
            .iter()
            .find(|line| (line.y..line.y + line.layout.height).contains(&position.y))?;
        let start = line.span.range.start;
        let character = line
            .layout
            .character_at(Point::new(position.x, position.y - line.y))?;
        Some(start + character.start..start + character.end)
    }

    /// The offset of the link under a point in the window, whatever a click there does, and where
    /// its row shows it.
    pub fn link_under(&self, position: Point<Pixels>, cx: &App) -> Option<(usize, Bounds<Pixels>)> {
        let links = self.links.as_ref()?;
        let frame = self.frame.as_ref()?;
        if !frame.bounds.contains(&position) {
            return None;
        }
        let position = position - frame.origin;
        let line = frame
            .lines
            .iter()
            .find(|line| (line.y..line.y + line.layout.height).contains(&position.y))?;
        let start = line.span.range.start;
        let (offset, row) = line
            .layout
            .place_at(point(position.x, position.y - line.y))?;
        let link = (links.find)(start + offset, cx)?;
        let range = link.range.start.saturating_sub(start)..link.range.end.saturating_sub(start);
        let shown = line.layout.extent_in_row(row, &range)?;
        let top = line.y + row.top;
        let corners = (point(shown.start, top), point(shown.end, top + row.height));
        let bounds = Bounds::from_corners(frame.origin + corners.0, frame.origin + corners.1);
        Some((start + offset, bounds))
    }

    fn link_at(&self, position: Point<Pixels>, modifiers: &Modifiers, cx: &App) -> Option<usize> {
        let links = self.links.as_ref()?;
        let has_command = modifiers.secondary(cx);
        if !self.is_reading && !has_command && modifiers.modified() {
            return None;
        }
        let offset = self.character_at(position)?.start;
        let link = (links.find)(offset, cx)?;
        let opens = self.is_reading || has_command || self.opens_on_click(&link);
        opens.then_some(offset)
    }

    /// A plain click in a link whose syntax shows is for its text.
    fn opens_on_click(&self, link: &ClickableLink) -> bool {
        let is_touched = |selections: &Selections| {
            selections.iter().any(|selection| {
                let range = selection.range();
                range.start <= link.range.end && link.range.start <= range.end
            })
        };
        link.opens_on_click
            && !self.is_source()
            && !self.display.revealing.as_ref().is_some_and(is_touched)
    }

    /// Whether a press at `position` is for a link and not for the text. The link opens when the
    /// button is released on it. A plain press is for the text too, so that a selection can start
    /// in a link.
    pub(crate) fn press_link(
        &mut self,
        position: Point<Pixels>,
        modifiers: &Modifiers,
        cx: &App,
    ) -> bool {
        self.is_link_pressed = self.link_at(position, modifiers, cx).is_some();
        self.is_link_pressed && !self.is_reading && modifiers.secondary(cx)
    }

    /// What opens the link at `position` when the press was on a link too. The caret goes back to
    /// where it was before the press.
    pub(crate) fn release_link(
        &mut self,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> Option<impl FnOnce(&mut App) + use<>> {
        let has_selected =
            (self.is_reading || self.drag.is_some()) && !self.selections.primary().is_caret();
        if !std::mem::take(&mut self.is_link_pressed) || has_selected {
            return None;
        }
        let offset = self.link_at(position, &modifiers, cx)?;
        let links = self.links.clone()?;
        if let Some(before) = self.drag.as_ref().map(Drag::before)
            && !self.is_reading
        {
            self.set_selections_without_scrolling(before.clone(), cx);
        }
        Some(move |cx: &mut App| links.open(offset, &modifiers, cx))
    }

    pub(crate) fn point_at_links(
        &mut self,
        position: Point<Pixels>,
        modifiers: &Modifiers,
        cx: &mut Context<Self>,
    ) {
        let points_at_link = self.link_at(position, modifiers, cx).is_some();
        if self.points_at_link != points_at_link {
            self.points_at_link = points_at_link;
            cx.notify();
        }
    }
}
