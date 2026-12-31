use crate::support::{EditorTest, text};
use editor::{Bias, Decoration, DecorationSet, MarkStyle, Selection, Widget};
use gpui::{IntoElement, Styled, TestAppContext, TextStyleRefinement, div, px, size};
use proptest::{prelude::*, sample::Index};

fn inline_square(key: usize) -> Widget {
    Widget::new(("square", key), |_, _, _| {
        div().size(px(30.)).into_any_element()
    })
    .estimated_size(size(px(30.), px(30.)))
}

fn large() -> MarkStyle {
    MarkStyle {
        text: TextStyleRefinement {
            font_size: Some(px(20.).into()),
            ..TextStyleRefinement::default()
        },
        ..MarkStyle::default()
    }
}

/// Every caret can be clicked: a click where a caret is drawn puts a caret at the same place. The
/// test text system cannot draw right-to-left text, which has its own tests. Widgets that replace
/// nothing have only one of their edges as a caret position, so they are left out too.
#[gpui::test]
fn carets_and_clicks_agree(cx: &mut TestAppContext) {
    let mut test = EditorTest::wrapped("", 30, cx);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 16,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let strategy = (
        text(1..30),
        prop::collection::vec((any::<Index>(), any::<Index>(), 0..3usize), 0..8),
    );
    let layer = test.layer();
    let test = std::cell::RefCell::new(test);
    runner
        .run(&strategy, |(text, decorations)| {
            let mut test = test.borrow_mut();
            let text = text.replace("שלום", "");
            test.edit(|editor, _, cx| {
                editor.select_all(cx);
                editor.insert(&text, editor::EditKind::Other, cx);
                let snapshot = editor.snapshot().clone();
                let decorations = decorations.iter().enumerate().filter_map(|(key, (a, b, kind))| {
                    let a = a.index(snapshot.len() + 1);
                    let b = (a + b.index(12)).min(snapshot.len());
                    let a = snapshot.clip_offset(a, Bias::Left);
                    let b = snapshot.clip_offset(b, Bias::Right).max(a);
                    match kind {
                        0 if a < b => Some(Decoration::hide(a..b)),
                        1 if a < b => Some(Decoration::replace(a..b, inline_square(key))),
                        2 if a < b => Some(Decoration::mark(a..b, large())),
                        _ => None,
                    }
                });
                let set = DecorationSet::new(&snapshot, decorations.collect::<Vec<_>>()).unwrap();
                editor.set_decorations(layer, set, cx);
                editor.set_selections(Selection::caret(0), cx);
            });
            let text = test.read(|editor| editor.snapshot().clone());
            let visible = test.read(|editor| editor.visible_range()).unwrap();
            for offset in
                visible.filter(|offset| text.clip_offset(*offset, Bias::Left) == *offset) {
                for affinity in [Bias::Left, Bias::Right] {
                    let caret = test
                        .read(|editor| editor.caret_bounds(offset, affinity))
                        .unwrap();
                    let position = caret.center();
                    let (hit, hit_affinity) = test
                        .read(|editor| editor.offset_for_position(position))
                        .unwrap();
                    let hit_caret = test
                        .read(|editor| editor.caret_bounds(hit, hit_affinity))
                        .unwrap();
                    prop_assert!(
                        (hit_caret.left() - caret.left()).abs() < px(1.),
                        "{offset} {affinity:?} at {caret:?} hits {hit} {hit_affinity:?} at {hit_caret:?}"
                    );
                }
            }
            Ok(())
        })
        .unwrap();
}
