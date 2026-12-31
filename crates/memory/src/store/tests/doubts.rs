use pretty_assertions::assert_eq;

use super::*;

impl Fixture {
    fn disputed(&self, title: &str, with: &[&Written]) -> Written {
        let verdicts: Vec<_> = with
            .iter()
            .map(|with| Verdict::Disagrees(with.memory))
            .collect();
        self.create_with(title, "Text", &verdicts)
    }

    fn doubts(&self) -> Vec<(String, String)> {
        let doubts = self.store.doubts().unwrap().into_iter();
        let name = |side: Disputed| side.path.split_extension().0.to_owned();
        doubts
            .map(|doubt| (name(doubt.new), name(doubt.old)))
            .collect()
    }
}

fn pair(new: &str, old: &str) -> (String, String) {
    (new.to_owned(), old.to_owned())
}

#[test]
fn the_person_keeps_one_of_two_memories_and_can_take_it_back() {
    for (decision, kept, gone) in [
        (Decision::KeepNew, "New", "Old"),
        (Decision::KeepOld, "Old", "New"),
    ] {
        let fixture = Fixture::new();
        let old = fixture.create("Old", "Text");
        let new = fixture.disputed("New", &[&old]);
        assert_eq!(fixture.doubts(), [pair("New", "Old")]);
        let before = [&old, &new].map(|side| fixture.text(&side.path));

        let doubt = fixture.store.doubts().unwrap().remove(0);
        let change = fixture.store.decide(&doubt, decision).unwrap();
        let of = |name: &str| fixture.memory(&path(&format!("Memory/{name}.md")));
        assert_eq!(of(kept).status, Status::Active);
        assert_eq!(of(kept).supersedes, [format!("[[{gone}]]")]);
        assert_eq!(of(gone).status, Status::Superseded);
        assert_eq!(of("New").disagrees_with, [""; 0]);
        assert_eq!(fixture.store.unreviewed().unwrap(), []);
        assert_eq!(fixture.doubts(), []);

        let past = fixture.store.history(1).unwrap().remove(0);
        assert_eq!(
            (past.change.id, past.change.agent, past.change.action),
            (change, None, Action::KeepOne)
        );
        assert_eq!(fixture.store.undo(change).unwrap(), Undone::Restored);
        assert_eq!([&old, &new].map(|side| fixture.text(&side.path)), before);
        assert_eq!(fixture.doubts(), [pair("New", "Old")]);
    }
}

#[test]
fn a_memory_can_disagree_with_several_and_each_is_decided_alone() {
    let fixture = Fixture::new();
    let old = [fixture.create("A", "Text"), fixture.create("B", "Text")];
    let new = fixture.disputed("New", &[&old[0], &old[1]]);
    let doubts = fixture.store.doubts().unwrap();
    assert_eq!(fixture.doubts(), [pair("New", "A"), pair("New", "B")]);

    fixture
        .store
        .decide(&doubts[0], Decision::KeepBoth)
        .unwrap();
    assert_eq!(fixture.memory(&new.path).disagrees_with, ["[[B]]"]);
    assert_eq!(fixture.memory(&new.path).supersedes, [""; 0]);
    assert_eq!(fixture.memory(&old[0].path).status, Status::Active);

    let before = fixture.files();
    let stale = fixture.store.decide(&doubts[1], Decision::KeepOld);
    assert!(matches!(
        stale,
        Err(StoreError::Vault(vault::Error::Conflict { .. }))
    ));
    assert_eq!(fixture.files(), before);

    fixture
        .store
        .retire(&fixture.access, old[1].memory)
        .unwrap();
    assert_eq!(fixture.doubts(), []);
}

#[test]
fn a_link_that_leads_nowhere_only_ends_the_doubt() {
    let fixture = Fixture::new();
    let old = fixture.create("Old", "Text");
    let new = fixture.disputed("New", &[&old]);
    let text = fixture.text(&new.path);
    let link = "\"[[Old]]\"";
    assert!(text.contains(link), "{text}");
    for other in [
        "\"[[Gone]]\"",
        "\"[[New]]\"",
        "\"[[\"",
        "\"\"",
        "7",
        "{ a: 1 }",
    ] {
        fixture.write(new.path.as_str(), &text.replace(link, other));
        assert_eq!(fixture.doubts(), [], "{other}");
        assert_eq!(fixture.store.memories().unwrap().len(), 2, "{other}");
    }
    fixture.write(
        new.path.as_str(),
        &text.replace(link, "\"[[Memory/Old.md|then]]\""),
    );
    assert_eq!(fixture.doubts(), [pair("New", "Old")]);
}
