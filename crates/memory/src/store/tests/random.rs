use proptest::{collection::vec, prelude::*, sample::Index};

use super::*;

#[derive(Clone, Debug)]
enum Move {
    Create,
    Update(Index),
    Supersede(Index, Index),
    Retire(Index),
    Suggest,
    PersonWrites(Index),
    PersonWritesElsewhere,
    PersonRenames(Index),
    Accept(Index),
    AcceptWithEdits(Index),
    Undo(Index),
    AcceptSuggestion(Index),
}

fn moves() -> impl Strategy<Value = Move> {
    let index = any::<Index>;
    prop_oneof![
        2 => Just(Move::Create),
        3 => index().prop_map(Move::Update),
        2 => (index(), index()).prop_map(|(one, other)| Move::Supersede(one, other)),
        1 => index().prop_map(Move::Retire),
        1 => Just(Move::Suggest),
        3 => index().prop_map(Move::PersonWrites),
        1 => Just(Move::PersonWritesElsewhere),
        1 => index().prop_map(Move::PersonRenames),
        2 => index().prop_map(Move::Accept),
        1 => index().prop_map(Move::AcceptWithEdits),
        4 => index().prop_map(Move::Undo),
        1 => index().prop_map(Move::AcceptSuggestion),
    ]
}

struct Game {
    fixture: Fixture,
    changes: Vec<ChangeId>,
    /// Lines that the person wrote and nobody removed.
    lines: Vec<String>,
    turn: usize,
}

impl Game {
    fn notes(&self) -> Vec<(VaultPath, String)> {
        let folder = self.fixture.folder.path();
        files(folder)
            .into_iter()
            .filter(|(name, _)| name.starts_with("Memory/") || name.starts_with("Work/"))
            .filter_map(|(name, bytes)| Some((path(&name), String::from_utf8(bytes?).unwrap())))
            .collect()
    }

    fn memories(&self) -> Vec<(VaultPath, String, MemoryNote)> {
        self.notes()
            .into_iter()
            .filter_map(|(path, text)| {
                let note = MemoryNote::read(&text).ok()?;
                Some((path, text, note))
            })
            .collect()
    }

    fn active(&self) -> Vec<MemoryId> {
        self.memories()
            .into_iter()
            .filter(|(.., note)| note.status == Status::Active)
            .map(|(.., note)| note.id)
            .collect()
    }

    fn new_line(&mut self) -> String {
        let line = format!("person {}\n", self.turn);
        self.lines.push(line.clone());
        line
    }

    fn play(&mut self, next: &Move) {
        self.turn += 1;
        let turn = self.turn;
        let store = self.fixture.store.clone();
        let agent = format!("agent-{}", turn / MAX_WRITES_PER_MINUTE);
        let access = access_of(&self.fixture.vault, &agent);
        let pick =
            |index: &Index, ids: &[MemoryId]| ids.get(index.index(ids.len().max(1))).copied();
        let title = format!("Title {}", turn % 3);
        let memory = new_memory(&title, &format!("<agent {turn}>"));
        let agents_text = |text: &str| {
            let start = text.find('<').unwrap();
            text[start..=text.find('>').unwrap()].to_owned()
        };
        match next {
            Move::Create => {
                let written = store.create(&access, &memory, &[], &[]).unwrap();
                self.changes.push(written.change);
            }
            Move::Supersede(one, other) => {
                let active = self.active();
                let verdicts: Vec<_> = [one, other]
                    .into_iter()
                    .filter_map(|index| pick(index, &active))
                    .map(Verdict::Superseded)
                    .collect();
                let written = store.create(&access, &memory, &[], &verdicts).unwrap();
                self.changes.push(written.change);
            }
            Move::Update(index) => {
                if let Some(id) = pick(index, &self.active()) {
                    let memories = self.memories();
                    let (_, text, _) = memories.iter().find(|(.., note)| note.id == id).unwrap();
                    let edits = [edit(&agents_text(text), &format!("<agent {turn}>"))];
                    let written = store.update(&access, id, &edits).unwrap();
                    self.changes.push(written.change);
                }
            }
            Move::Retire(index) => {
                if let Some(id) = pick(index, &self.active()) {
                    let written = store.retire(&access, id).unwrap();
                    self.changes.push(written.change);
                }
            }
            Move::Suggest => {
                let note = path("Work/note.md");
                let edits = [edit(
                    &agents_text(&self.fixture.text(&note)),
                    &format!("<agent {turn}>"),
                )];
                let before = self.fixture.text(&note);
                store.suggest(&access, &note, &edits, None).unwrap();
                assert_eq!(self.fixture.text(&note), before);
            }
            Move::PersonWrites(index) => {
                let memories = self.memories();
                if !memories.is_empty() {
                    let (path, text, _) = index.get(&memories);
                    let text = format!("{text}{}", self.new_line());
                    self.fixture.write(path.as_str(), &text);
                }
            }
            Move::PersonWritesElsewhere => {
                let text = self.fixture.text(&path("Work/note.md")) + &self.new_line();
                self.fixture.write("Work/note.md", &text);
            }
            Move::PersonRenames(index) => {
                let memories = self.memories();
                if !memories.is_empty() {
                    let (from, ..) = index.get(&memories);
                    let to = path(&format!("Memory/moved/{turn}.md"));
                    self.fixture.vault.refresh(&path("Memory")).unwrap();
                    self.fixture.vault.rename(from, &to).unwrap();
                }
            }
            Move::Accept(index) | Move::AcceptWithEdits(index) => {
                let waiting = store.unreviewed().unwrap();
                if waiting.is_empty() {
                    return;
                }
                let memory = index.get(&waiting);
                if matches!(next, Move::Accept(_)) {
                    store.accept(&memory.path, memory.revision).unwrap();
                } else {
                    let text = format!("{}{}", memory.text, self.new_line());
                    store
                        .accept_with_edits(&memory.path, memory.revision, &text)
                        .unwrap();
                }
                assert!(self.fixture.memory(&memory.path).is_reviewed);
            }
            Move::Undo(index) => {
                if !self.changes.is_empty() {
                    self.undo(*index.get(&self.changes));
                }
            }
            Move::AcceptSuggestion(index) => {
                let open = store.suggestions().unwrap();
                if open.is_empty() {
                    return;
                }
                let suggestion = index.get(&open);
                let before = self.fixture.text(&path("Work/note.md"));
                let answered = store.accept_suggestion(suggestion.suggestion.id).unwrap();
                let after = self.fixture.text(&path("Work/note.md"));
                match answered {
                    Answered::Applied { change, .. } => {
                        assert_eq!(after, suggestion.suggestion.after);
                        self.changes.extend(change);
                    }
                    Answered::Changed(_) | Answered::Rejected => assert_eq!(after, before),
                }
            }
        }
    }

    fn undo(&self, id: ChangeId) {
        let record = self
            .fixture
            .changes()
            .into_iter()
            .find(|change| change["id"] == id.to_string())
            .unwrap();
        let text_of = |memory: &serde_json::Value| {
            if memory.is_null() {
                return self.fixture.text(&path("Work/note.md")).into();
            }
            self.memories()
                .into_iter()
                .find(|(.., note)| note.id.to_string() == memory.as_str().unwrap())
                .map(|(_, text, _)| serde_json::Value::from(text))
                .unwrap_or_default()
        };
        let before = self.notes();
        match self.fixture.store.undo(id).unwrap() {
            Undone::Restored => {
                for note in record["notes"].as_array().unwrap() {
                    assert_eq!(text_of(&note["memory"]), note["before"]);
                }
            }
            Undone::Changed(notes) => {
                assert!(!notes.is_empty());
                assert_eq!(self.notes(), before);
            }
        }
    }

    fn check(&self) {
        let notes = self.notes();
        for line in &self.lines {
            assert!(
                notes.iter().any(|(_, text)| text.contains(line)),
                "lost {line:?}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 32,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn no_order_of_events_loses_what_the_person_wrote(moves in vec(moves(), 1..24)) {
        let fixture = Fixture::new();
        fixture.write("Work/note.md", "# Work\n\n<agent 0>\n");
        let mut game = Game { fixture, changes: Vec::new(), lines: Vec::new(), turn: 0 };
        for next in &moves {
            game.play(next);
            game.check();
        }
    }
}
