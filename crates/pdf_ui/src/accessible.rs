//! What a screen reader reads of the pages, which are pictures.

use gpui::{
    AnyElement, Bounds, InteractiveElement, IntoElement, Pixels, StatefulInteractiveElement,
    Styled, accesskit::Role, div,
};
use pdf::{PageText, Rect};

/// The lines of a page, each at its place. Nothing of them shows.
pub(crate) fn lines(text: &PageText, place: impl Fn(&Rect) -> Bounds<Pixels>) -> Vec<AnyElement> {
    let mut end = 0;
    let lines = text.text.split_inclusive('\n').filter_map(|line| {
        let start = end;
        end += line.len();
        let words = line.trim().to_owned();
        let bounds = text.bounds_of(&(start..end)).into_iter();
        let bounds = place(&bounds.reduce(|line, part| line.union(&part))?);
        (!words.is_empty()).then(|| {
            div()
                .id(("line", start))
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
                .role(Role::Paragraph)
                .aria_label(words)
                .into_any_element()
        })
    });
    lines.collect()
}
