use gpui::{
    AnyElement, App, AvailableSpace, IntoElement, Pixels, Point, Styled, Window, canvas, px,
};

/// How close something over the text comes to the edge of the window.
pub(crate) const WINDOW_MARGIN: Pixels = px(8.);

/// Something that belongs to a place in the text, such as the caret. `place` runs once the editor
/// before it in the same view is laid out.
pub(crate) fn over_text(
    place: impl Fn(&Window, &App) -> Option<AnyElement> + 'static,
) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let mut layer = place(window, cx)?;
            let available = window.viewport_size().map(AvailableSpace::Definite);
            layer.prepaint_as_root(Point::default(), available, window, cx);
            Some(layer)
        },
        |_, layer: Option<AnyElement>, window, cx| {
            if let Some(mut layer) = layer {
                layer.paint(window, cx);
            }
        },
    )
    .absolute()
    .size_0()
}
