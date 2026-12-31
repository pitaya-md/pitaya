use crate::support::{char_boundary, disjoint_ranges, text};
use editor::{Bias, Buffer, Decoration, DecorationSet, MarkStyle, Snapshot, Widget};
use gpui::{AppContext, Empty, IntoElement, TestAppContext};
use proptest::{prelude::*, sample::Index};
use std::ops::Range;

fn decorations(snapshot: &Snapshot, points: &[(Index, Index, bool)]) -> Vec<Decoration> {
    let widget = |key: usize| Widget::new(("widget", key), |_, _, _| Empty.into_any_element());
    points
        .iter()
        .enumerate()
        .map(|(key, (a, b, is_reversible))| {
            let a = char_boundary(snapshot, a);
            let b = char_boundary(snapshot, b);
            let range = a.min(b)..a.max(b);
            let decoration = if range.is_empty() {
                Decoration::inline(a, key as i32 % 3 - 1, widget(key))
            } else if key % 2 == 0 {
                Decoration::hide(range.clone())
            } else {
                Decoration::mark(range.clone(), MarkStyle::default())
            };
            if *is_reversible {
                decoration.revealed_by(range)
            } else {
                decoration
            }
        })
        .collect()
}

fn ranges(set: &DecorationSet) -> Vec<Range<usize>> {
    set.iter().map(|decoration| decoration.range()).collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(16)
    })]

    #[test]
    fn anchored_ranges_survive_edits_in_order(
        text in text(0..60),
        points in prop::collection::vec(any::<(Index, Index, bool)>(), 0..200),
        rounds in prop::collection::vec(
            prop::collection::vec((any::<Index>(), "[a-z\né]{0,3}"), 0..8),
            1..5,
        ),
    ) {
        let cx = TestAppContext::single();
        let buffer = cx.update(|cx| cx.new(|_| Buffer::new(&text)));
        let base = cx.read(|cx| buffer.read(cx).snapshot());
        let mut set = DecorationSet::new(&base, decorations(&base, &points)).unwrap();
        let original = set.clone();
        for edits in rounds {
            let points = edits.iter().map(|(point, _)| *point).collect::<Vec<_>>();
            let (changes, snapshot) = cx.update(|cx| buffer.update(cx, |buffer, cx| {
                let before = buffer.snapshot();
                let edits = disjoint_ranges(&before, &points)
                    .into_iter()
                    .zip(edits.iter().map(|(_, text)| text.as_str()));
                buffer.edit(edits, cx).unwrap();
                (buffer.changes_since(&before), buffer.snapshot())
            }));
            let mapped = set.map(&changes, &snapshot);
            let found = ranges(&mapped);
            prop_assert!(found.is_sorted_by_key(|range| range.start));
            for range in &found {
                prop_assert!(range.start <= range.end && range.end <= snapshot.len());
                prop_assert!(snapshot.is_char_boundary(range.start));
                prop_assert!(snapshot.is_char_boundary(range.end));
            }
            prop_assert!(mapped.len() <= set.len());
            let kept = set.iter().filter(|decoration| {
                let range = decoration.range();
                changes.edits().iter().all(|edit| {
                    edit.range.end < range.start || edit.range.start > range.end
                })
            });
            for decoration in kept {
                let range = decoration.range();
                let expected = changes.map_offset(range.start, Bias::Right)
                    ..changes.map_offset(range.end, Bias::Left);
                prop_assert!(
                    mapped.iter().any(|other| {
                        other.range() == expected && other.kind() == decoration.kind()
                    }),
                    "{range:?} should be at {expected:?}"
                );
            }
            set = mapped;
        }
        prop_assert_eq!(original.base().version(), base.version());
    }

    #[test]
    fn a_splice_equals_a_new_set(
        text in text(0..60),
        points in prop::collection::vec(any::<(Index, Index, bool)>(), 0..200),
        rounds in prop::collection::vec(
            (any::<(Index, Index)>(), prop::collection::vec(any::<(Index, Index, bool)>(), 0..80)),
            1..6,
        ),
    ) {
        let snapshot = Buffer::new(&text).snapshot();
        let mut expected = decorations(&snapshot, &points);
        let mut set = DecorationSet::new(&snapshot, expected.clone()).unwrap();
        for ((a, b), points) in rounds {
            let (a, b) = (char_boundary(&snapshot, &a), char_boundary(&snapshot, &b));
            let range = a.min(b)..a.max(b);
            let is_inside = |offset: usize| {
                range.contains(&offset) || offset == range.end && offset == snapshot.len()
            };
            let added = decorations(&snapshot, &points)
                .into_iter()
                .filter(|added| is_inside(added.range().start))
                .collect::<Vec<_>>();
            expected.retain(|old| !is_inside(old.range().start));
            expected.extend(added.clone());
            set = set.splice(range, added).unwrap();
            let sorted = DecorationSet::new(&snapshot, expected.clone()).unwrap();
            let all = |set: &DecorationSet| {
                let mut all = set.iter().map(|item| format!("{item:?}")).collect::<Vec<_>>();
                all.sort();
                all
            };
            prop_assert_eq!(set.len(), sorted.len());
            prop_assert!(ranges(&set).is_sorted_by_key(|range| range.start));
            prop_assert_eq!(all(&set), all(&sorted));
        }
    }
}
