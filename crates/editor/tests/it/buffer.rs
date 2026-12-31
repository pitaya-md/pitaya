use crate::support::{char_boundary, disjoint_ranges, text};
use editor::{Bias, Buffer, ChangeSet, EditError, EditKind, Selection, Selections, Snapshot};
use gpui::{AppContext, Entity, TestAppContext};
use pretty_assertions::assert_eq;
use proptest::{prelude::*, sample::Index};
use std::time::Duration;

#[derive(Clone, Debug)]
struct EditPlan {
    points: Vec<Index>,
    texts: Vec<String>,
}

fn edit_plan() -> impl Strategy<Value = EditPlan> {
    (
        prop::collection::vec(any::<Index>(), 2..8),
        prop::collection::vec(text(0..4), 4),
    )
        .prop_map(|(points, texts)| EditPlan { points, texts })
}

/// Puts some of `texts` into the text, and deletes other parts.
fn plan_with(texts: &'static str) -> impl Strategy<Value = EditPlan> {
    (
        prop::collection::vec(any::<Index>(), 2..6),
        prop::collection::vec(texts, 3),
    )
        .prop_map(|(points, texts)| EditPlan { points, texts })
}

#[derive(Clone, Debug)]
enum SharedStep {
    Own(EditPlan),
    Others(Vec<(Index, String)>),
    Undo,
    Redo,
}

fn shared_step() -> impl Strategy<Value = SharedStep> {
    let others = prop::collection::vec((any::<Index>(), "[A-Z]{1,3}"), 1..3);
    prop_oneof![
        4 => plan_with("[0-9]{0,3}").prop_map(SharedStep::Own),
        4 => others.prop_map(SharedStep::Others),
        2 => Just(SharedStep::Undo),
        1 => Just(SharedStep::Redo),
    ]
}

impl EditPlan {
    fn changes(&self, snapshot: &Snapshot) -> ChangeSet {
        let ranges = disjoint_ranges(snapshot, &self.points);
        let edits = ranges
            .into_iter()
            .zip(self.texts.iter().map(String::as_str));
        ChangeSet::new(snapshot, edits).unwrap()
    }
}

#[derive(Clone, Debug)]
enum Step {
    Edit(EditPlan, bool),
    Amend(EditPlan),
    Undo,
    Redo,
    Wait,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (edit_plan(), any::<bool>()).prop_map(|(plan, typing)| Step::Edit(plan, typing)),
        2 => edit_plan().prop_map(Step::Amend),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
        1 => Just(Step::Wait),
    ]
}

fn buffer(cx: &mut TestAppContext, text: &str) -> Entity<Buffer> {
    cx.new(|_| Buffer::new(text))
}

fn snapshot(cx: &TestAppContext, buffer: &Entity<Buffer>) -> Snapshot {
    buffer.read_with(cx, |buffer, _| buffer.snapshot())
}

fn transact(cx: &mut TestAppContext, buffer: &Entity<Buffer>, changes: ChangeSet, kind: EditKind) {
    let selections = Selections::from(Selection::caret(0));
    buffer.update(cx, |buffer, cx| {
        buffer
            .transact(changes, kind, selections.clone(), selections, cx)
            .unwrap()
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn undo_inverts_every_edit_and_redo_reapplies_it(
        initial in text(0..20),
        steps in prop::collection::vec(step(), 1..24),
    ) {
        let cx = &mut TestAppContext::single();
        let buffer = buffer(cx, &initial);
        for step in steps {
            let current = snapshot(cx, &buffer);
            match step {
                Step::Edit(plan, typing) => {
                    let kind = if typing { EditKind::Typing } else { EditKind::Other };
                    transact(cx, &buffer, plan.changes(&current), kind);
                }
                Step::Amend(plan) => {
                    if buffer.read_with(cx, |buffer, _| buffer.can_undo()) {
                        let changes = plan.changes(&current);
                        buffer.update(cx, |buffer, cx| buffer.amend(changes, cx)).unwrap();
                    }
                }
                Step::Undo => {
                    let undone = buffer.update(cx, |buffer, cx| buffer.undo(cx).is_some());
                    if undone {
                        buffer.update(cx, |buffer, cx| buffer.redo(cx));
                        prop_assert_eq!(snapshot(cx, &buffer).to_string(), current.to_string());
                        buffer.update(cx, |buffer, cx| buffer.undo(cx));
                    }
                }
                Step::Redo => {
                    buffer.update(cx, |buffer, cx| buffer.redo(cx));
                }
                Step::Wait => cx.executor().advance_clock(Duration::from_secs(1)),
            }
        }
        while buffer.update(cx, |buffer, cx| buffer.redo(cx).is_some()) {}
        let latest = snapshot(cx, &buffer).to_string();
        while buffer.update(cx, |buffer, cx| buffer.undo(cx).is_some()) {}
        prop_assert_eq!(snapshot(cx, &buffer).to_string(), initial);
        while buffer.update(cx, |buffer, cx| buffer.redo(cx).is_some()) {}
        prop_assert_eq!(snapshot(cx, &buffer).to_string(), latest);
    }

    #[test]
    fn undo_leaves_what_others_wrote(
        initial in "[a-z\\n]{0,20}",
        steps in prop::collection::vec(shared_step(), 1..24),
    ) {
        let cx = &mut TestAppContext::single();
        let buffer = buffer(cx, &initial);
        let mut written = 0;
        for step in steps {
            let current = snapshot(cx, &buffer);
            match step {
                SharedStep::Own(plan) => {
                    transact(cx, &buffer, plan.changes(&current), EditKind::Typing);
                    cx.executor().advance_clock(Duration::from_millis(300));
                }
                SharedStep::Others(inserts) => {
                    let mut inserts = inserts
                        .iter()
                        .map(|(place, text)| (char_boundary(&current, place), text.as_str()))
                        .collect::<Vec<_>>();
                    inserts.sort_unstable();
                    inserts.dedup_by_key(|(place, _)| *place);
                    written += inserts.iter().map(|(_, text)| text.len()).sum::<usize>();
                    let inserts = inserts.into_iter().map(|(place, text)| (place..place, text));
                    let changes = ChangeSet::new(&current, inserts).unwrap();
                    buffer.update(cx, |buffer, cx| buffer.receive(changes, cx)).unwrap();
                }
                SharedStep::Undo => drop(buffer.update(cx, |buffer, cx| buffer.undo(cx))),
                SharedStep::Redo => drop(buffer.update(cx, |buffer, cx| buffer.redo(cx))),
            }
        }
        while buffer.update(cx, |buffer, cx| buffer.redo(cx).is_some()) {}
        let latest = snapshot(cx, &buffer).to_string();
        while buffer.update(cx, |buffer, cx| buffer.undo(cx).is_some()) {}
        let undone = snapshot(cx, &buffer).to_string();
        let (others, own): (String, String) =
            undone.chars().partition(|letter| letter.is_ascii_uppercase());
        prop_assert_eq!(own, initial);
        prop_assert_eq!(others.len(), written);
        while buffer.update(cx, |buffer, cx| buffer.redo(cx).is_some()) {}
        prop_assert_eq!(snapshot(cx, &buffer).to_string(), latest);
    }

    #[test]
    fn changes_since_an_old_snapshot_lead_to_the_current_text(
        initial in text(0..20),
        plans in prop::collection::vec(edit_plan(), 1..10),
    ) {
        let cx = &mut TestAppContext::single();
        let edited = buffer(cx, &initial);
        let mut history = vec![snapshot(cx, &edited)];
        for plan in plans {
            let changes = plan.changes(&snapshot(cx, &edited));
            transact(cx, &edited, changes, EditKind::Other);
            history.push(snapshot(cx, &edited));
        }
        let latest = snapshot(cx, &edited);
        for older in history {
            let changes = edited.read_with(cx, |buffer, _| buffer.changes_since(&older));
            prop_assert_eq!(changes.new_len(), latest.len());
            let replayed = buffer(cx, &older.to_string());
            transact(cx, &replayed, changes, EditKind::Other);
            prop_assert_eq!(snapshot(cx, &replayed).to_string(), latest.to_string());
        }
    }

    #[test]
    fn positions_keep_their_order_and_stay_on_character_boundaries(
        initial in text(0..20),
        plan in edit_plan(),
        positions in prop::collection::vec(any::<Index>(), 1..12),
    ) {
        let cx = &mut TestAppContext::single();
        let buffer = buffer(cx, &initial);
        let before = snapshot(cx, &buffer);
        let changes = plan.changes(&before);
        transact(cx, &buffer, changes.clone(), EditKind::Other);
        let after = snapshot(cx, &buffer);

        let mut offsets = positions
            .iter()
            .map(|position| char_boundary(&before, position))
            .collect::<Vec<_>>();
        offsets.sort_unstable();
        for bias in [Bias::Left, Bias::Right] {
            let mapped = offsets
                .iter()
                .map(|offset| changes.map_offset(*offset, bias))
                .collect::<Vec<_>>();
            prop_assert!(mapped.is_sorted());
            prop_assert!(mapped.iter().all(|offset| after.is_char_boundary(*offset)));
        }
        for offset in offsets {
            prop_assert!(
                changes.map_offset(offset, Bias::Left) <= changes.map_offset(offset, Bias::Right)
            );
        }
    }

    #[test]
    fn grapheme_steps_match_the_segmented_text(content in text(0..30)) {
        use unicode_segmentation::UnicodeSegmentation;
        let cx = &mut TestAppContext::single();
        let entity = buffer(cx, &content);
        let snapshot = snapshot(cx, &entity);
        let mut offset = 0;
        for grapheme in content.graphemes(true) {
            let next = snapshot.next_grapheme(offset);
            prop_assert_eq!(next, offset + grapheme.len());
            prop_assert_eq!(snapshot.previous_grapheme(next), offset);
            for inside in offset + 1..next {
                prop_assert_eq!(snapshot.clip_offset(inside, Bias::Left), offset);
                prop_assert_eq!(snapshot.clip_offset(inside, Bias::Right), next);
            }
            offset = next;
        }
    }
}

#[test]
fn invalid_edits_are_rejected_and_change_nothing() {
    let cx = &mut TestAppContext::single();
    let buffer = buffer(cx, "é!");
    let mut try_edit = |edits: Vec<(std::ops::Range<usize>, &'static str)>| {
        buffer.update(cx, |buffer, cx| buffer.edit(edits, cx))
    };
    assert_eq!(
        try_edit(vec![(0..9, "")]),
        Err(EditError::OutOfBounds {
            range: 0..9,
            len: 3
        })
    );
    assert_eq!(
        try_edit(vec![(1..2, "")]),
        Err(EditError::NotCharBoundary(1..2))
    );
    assert_eq!(
        try_edit(vec![(0..2, "a"), (0..3, "b")]),
        Err(EditError::Overlap(0..2, 0..3))
    );
    assert_eq!(snapshot(cx, &buffer).to_string(), "é!");
}

#[test]
fn line_breaks_are_preserved_and_new_ones_follow_the_file() {
    let cx = &mut TestAppContext::single();
    let entity = buffer(cx, "a\r\nb\n");
    let snapshot = snapshot(cx, &entity);
    assert_eq!(snapshot.line_count(), 3);
    assert_eq!(snapshot.line_range(0), 0..1);
    assert_eq!(snapshot.line_range(1), 3..4);
    assert_eq!(snapshot.line_range(2), 5..5);
    let line_ending = entity.read_with(cx, |buffer, _| buffer.line_ending());
    assert_eq!(line_ending.normalize("x\ny\r\nz"), "x\r\ny\r\nz");
}

#[gpui::test]
fn undo_does_not_bring_back_what_others_deleted(cx: &mut TestAppContext) {
    let buffer = buffer(cx, "one two three");
    buffer.update(cx, |buffer, cx| {
        buffer.edit([(4..7, "2, new")], cx).unwrap();
        let theirs = ChangeSet::new(&buffer.snapshot(), [(0..4, ""), (6..16, "THREE")]).unwrap();
        buffer.receive(theirs, cx).unwrap();
        assert_eq!(buffer.snapshot().to_string(), "2,THREE");
        buffer.undo(cx);
        assert_eq!(buffer.snapshot().to_string(), "twoTHREE");
        buffer.set_read_only(true);
        let theirs = ChangeSet::new(&buffer.snapshot(), [(0..0, "read ")]).unwrap();
        buffer.receive(theirs, cx).unwrap();
        assert_eq!(buffer.snapshot().to_string(), "read twoTHREE");
        assert!(buffer.is_read_only());
    });
}
