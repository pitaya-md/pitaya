use merge::{ConflictSide, Merge, merge_markdown, take_conflict_side};

/// One text with what the person typed over `base` and what something else made of `base` meanwhile.
/// Where both changed the same lines, what the person typed stays.
#[uniffi::export]
pub fn join_typed_text(base: &str, typed: &str, current: &str) -> String {
    let merged = match merge_markdown(base.as_bytes(), typed.as_bytes(), current.as_bytes()) {
        Merge::Clean(merged) => Some(merged.into_owned()),
        Merge::Conflict(marked) => take_conflict_side(&marked, ConflictSide::Local).ok(),
    };
    merged
        .and_then(|merged| String::from_utf8(merged).ok())
        .unwrap_or_else(|| typed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_and_a_change_in_another_place_both_stay() {
        let joined = join_typed_text("one\ntwo\n", "one\ntwo and more\n", "outside\none\ntwo\n");
        assert_eq!(joined, "outside\none\ntwo and more\n");
    }

    #[test]
    fn typed_text_wins_over_a_change_of_the_same_line() {
        let joined = join_typed_text("one\ntwo\n", "typed\ntwo\n", "outside\ntwo\nthree\n");
        assert_eq!(joined, "typed\ntwo\nthree\n");
    }

    /// The undo of a template joins what it made, the text of now and the text before it.
    #[test]
    fn the_undo_of_a_template_keeps_what_was_typed_since() {
        let before = "Intro\n\nEnd\n";
        let after = "---\nstatus: open\n---\nIntro\n# Meeting\n- one\n- two\n\nEnd\n";
        let undo = |now: &str| join_typed_text(after, now, before);
        assert_eq!(undo(after), before);
        let elsewhere = after.replace("End", "End, typed");
        assert_eq!(undo(&elsewhere), "Intro\n\nEnd, typed\n");
        let within = after.replace("- one", "- one, typed");
        assert_eq!(
            undo(&within),
            "Intro\n# Meeting\n- one, typed\n- two\n\nEnd\n"
        );
        let at_its_end = after.replace("- two\n", "- two\n- typed\n");
        assert_eq!(undo(&at_its_end), "Intro\n- typed\n\nEnd\n");
    }
}
