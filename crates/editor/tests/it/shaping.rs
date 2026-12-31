use crate::support::EditorTest;
use editor::Bias;
use gpui::{TestAppContext, TestDispatcher, px};
use gpui_platform_apple::AppleTextSystem;
use pretty_assertions::assert_eq;
use std::sync::Arc;

fn with_real_text(text: &str, test: impl FnOnce(&mut EditorTest)) {
    test(&mut EditorTest::new(text, &mut real_text()));
}

fn real_text() -> TestAppContext {
    let text_system = Arc::new(AppleTextSystem::new());
    TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system)
}

#[test]
fn clicks_land_where_carets_are_drawn_in_any_script() {
    for text in [
        "ab שלום cd 12 עולם.",
        "שלום ab עולם 12, cd",
        "e\u{301}👩‍👩‍👧🇧🇷 नमस्ते 漢字 مرحبا بالعالم",
        "office ffi fl",
    ] {
        with_real_text(text, |test| {
            let snapshot = test.read(|editor| editor.snapshot().clone());
            let mut offset = 0;
            while offset < snapshot.len() {
                let next = snapshot.next_grapheme(offset);
                for (offset, affinity) in [(offset, Bias::Right), (next, Bias::Left)] {
                    let left = |offset, affinity| {
                        test.read(|editor| editor.caret_bounds(offset, affinity))
                            .unwrap()
                    };
                    let caret = left(offset, affinity);
                    let mut point = caret.center();
                    point.x = caret.left();
                    let (hit, hit_affinity) = test
                        .read(|editor| editor.offset_for_position(point))
                        .unwrap();
                    let distance = (left(hit, hit_affinity).left() - caret.left()).abs();
                    assert!(
                        distance < px(0.5),
                        "{text:?}: {offset} {affinity:?} hits {hit} {hit_affinity:?}"
                    );
                }
                offset = next;
            }
        });
    }
}
