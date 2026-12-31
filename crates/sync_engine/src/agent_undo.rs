//! Takes the changes of one agent out of a note, and leaves what everybody else wrote.

use merge::{Merge, merge_file};
use sync::SyncPath;

/// Versions that the agent wrote one after the other, with nobody else between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The text right before the run, or nothing when the agent created the note with it.
    pub before: Option<Vec<u8>>,
    /// The last text of the run.
    pub last: Vec<u8>,
}

/// What a note becomes without the changes of the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undone {
    /// Others already replaced what the agent wrote.
    Same,
    Text(Vec<u8>),
    /// The agent created the note, and nobody else wrote in it.
    Gone,
    /// Nobody can tell the changes apart, so a person decides.
    ByHand,
}

/// `runs` come newest first. Each one is taken out alone, because a person may have written between
/// two of them.
pub fn undo_runs(path: &SyncPath, now: &[u8], runs: &[Run]) -> Undone {
    let mut text = now.to_vec();
    for run in runs {
        let Some(before) = &run.before else {
            return match text == run.last {
                true => Undone::Gone,
                false => Undone::ByHand,
            };
        };
        text = match merge_file(path.as_str(), Some(&run.last), before, &text) {
            Merge::Clean(text) => text.into_owned(),
            Merge::Conflict(_) => return Undone::ByHand,
        };
    }
    match text == now {
        true => Undone::Same,
        false => Undone::Text(text),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::{Run, Undone, undo_runs};

    fn undo(now: &str, runs: &[(Option<&str>, &str)]) -> Undone {
        let runs: Vec<_> = runs
            .iter()
            .map(|(before, last)| Run {
                before: before.map(|text| text.as_bytes().to_vec()),
                last: last.as_bytes().to_vec(),
            })
            .collect();
        undo_runs(&"note.md".parse().unwrap(), now.as_bytes(), &runs)
    }

    fn text(text: &str) -> Undone {
        Undone::Text(text.as_bytes().to_vec())
    }

    const PLAN: &str = "one\n\ntwo\n\nthree\n\nfour\n";

    #[test]
    fn what_a_person_wrote_between_two_changes_of_the_agent_stays() {
        let first = "one, agent\n\ntwo\n\nthree\n\nfour\n";
        let person = "one, agent\n\ntwo, person\n\nthree\n\nfour\n";
        let second = "one, agent\n\ntwo, person\n\nthree\n\nfour, agent\n";
        assert_eq!(
            undo(second, &[(Some(person), second), (Some(PLAN), first)]),
            text("one\n\ntwo, person\n\nthree\n\nfour\n")
        );
    }

    #[test]
    fn three_runs_are_taken_out_from_the_newest_to_the_oldest() {
        let texts = [
            PLAN,
            "one a\n\ntwo\n\nthree\n\nfour\n",
            "one a\n\ntwo p\n\nthree\n\nfour\n",
            "one a\n\ntwo p\n\nthree b\n\nfour\n",
            "one a\n\ntwo p\n\nthree b\n\nfour\n\nfive p\n",
            "one c\n\ntwo p\n\nthree b\n\nfour\n\nfive p\n",
            "one c\n\ntwo p\n\nthree b\n\nfour q\n\nfive p\n",
        ];
        let runs =
            [(4, 5), (2, 3), (0, 1)].map(|(before, last)| (Some(texts[before]), texts[last]));
        assert_eq!(
            undo(texts[6], &runs),
            text("one\n\ntwo p\n\nthree\n\nfour q\n\nfive p\n")
        );
    }

    #[test]
    fn a_line_that_a_person_changed_after_the_agent_is_left_to_a_person() {
        let agent = "one\n\ntwo, agent\n\nthree\n\nfour\n";
        let now = "one\n\ntwo, agent and person\n\nthree\n\nfour\n";
        assert_eq!(undo(now, &[(Some(PLAN), agent)]), Undone::ByHand);
        assert_eq!(undo(PLAN, &[(Some(PLAN), agent)]), Undone::Same);
    }

    #[test]
    fn a_note_of_the_agent_goes_only_when_nobody_else_wrote_in_it() {
        assert_eq!(undo("new\n", &[(None, "new\n")]), Undone::Gone);
        assert_eq!(undo("new\n\nmine\n", &[(None, "new\n")]), Undone::ByHand);
    }

    #[test]
    fn what_the_agent_deleted_comes_back() {
        let cut = "one\n\nfour\n";
        let now = "one\n\nfour\n\nfive\n";
        assert_eq!(
            undo(now, &[(Some(PLAN), cut)]),
            text("one\n\ntwo\n\nthree\n\nfour\n\nfive\n")
        );
    }
}
