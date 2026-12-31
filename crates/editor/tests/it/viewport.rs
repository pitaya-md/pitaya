use crate::support::EditorTest;
use editor::{Decoration, Widget};
use gpui::{IntoElement, Styled, TestAppContext, div, px};
use pretty_assertions::assert_eq;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn lines(count: usize) -> String {
    (0..count).map(|line| format!("line {line}\n")).collect()
}

#[gpui::test]
fn only_visible_lines_are_laid_out(cx: &mut TestAppContext) {
    let mut test = EditorTest::new(&lines(10_000), cx);
    let drawn = Arc::new(AtomicUsize::new(0));
    let decorations = (0..10_000)
        .map(|row| {
            let drawn = drawn.clone();
            let widget = Widget::new(("dot", row), move |_, _, _| {
                drawn.fetch_add(1, Ordering::Relaxed);
                div().size(px(6.)).into_any_element()
            });
            let start = test.read(|editor| editor.snapshot().line_range(row).start);
            Decoration::inline(start, 1, widget)
        })
        .collect();
    let layer = test.layer();
    test.decorate(layer, decorations);
    let drawn = drawn.load(Ordering::Relaxed);
    assert!((10..100).contains(&drawn), "drew {drawn} widgets");
    let visible = test.read(|editor| editor.visible_range()).unwrap();
    assert_eq!(visible, 0..69);
}
