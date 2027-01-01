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
}
