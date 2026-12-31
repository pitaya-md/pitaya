//! A process dies after each step of a write.

use std::{env, process::Command};

use pretty_assertions::assert_eq;

use super::{
    super::{change::ChangeRecord, session},
    *,
};

const CRASH_VAULT: &str = "PITAYA_TEST_CRASH_VAULT";
const CRASH_CHANGE: &str = "PITAYA_TEST_CRASH_CHANGE";
const CRASH_STEPS: &str = "PITAYA_TEST_CRASH_STEPS";
/// How Windows reports a process that aborts.
const STACK_BUFFER_OVERRUN: i32 = 0xC000_0409_u32.cast_signed();

type Files = BTreeMap<String, Option<Vec<u8>>>;

/// A vault, and a write to it that has not happened yet.
struct Scene {
    fixture: Fixture,
    old: Vec<Written>,
    change: Change,
    before: Files,
    after: Files,
}

fn notes_and_changes(root: &Path) -> Files {
    let mut files = files(root);
    files.retain(|name, bytes| {
        bytes.is_some()
            && ![".pitaya/cache", ".pitaya/history", ".pitaya/trash"]
                .iter()
                .any(|folder| name.starts_with(folder))
    });
    files
}

fn copy(from: &Path, to: &Path) {
    let mut files: Vec<_> = files(from).into_iter().collect();
    files.sort();
    for (name, bytes) in files {
        match bytes {
            Some(bytes) => fs::write(to.join(name), bytes).unwrap(),
            None => fs::create_dir_all(to.join(name)).unwrap(),
        }
    }
}

/// Does the write in a copy of the vault, to know its change file and its result.
fn rehearse(fixture: &Fixture, act: impl FnOnce(&Store) -> ChangeId) -> (Change, Files) {
    let copied = tempfile::tempdir().unwrap();
    copy(fixture.folder.path(), copied.path());
    let (vault, _events) = Vault::open(copied.path()).unwrap();
    let id = act(&Store::new(vault));
    let record = copied
        .path()
        .join(format!(".pitaya/memory/changes/{id}.json"));
    let record: ChangeRecord = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
    (
        record.into_change().unwrap(),
        notes_and_changes(copied.path()),
    )
}

fn supersede() -> Scene {
    let fixture = Fixture::new();
    let old = [fixture.create("A", "Text"), fixture.create("B", "Text")];
    let (change, after) = rehearse(&fixture, |store| {
        let verdicts = old.each_ref().map(|old| Verdict::Superseded(old.memory));
        let memory = new_memory("New", "Text");
        store
            .create(&fixture.access, &memory, &[], &verdicts)
            .unwrap()
            .change
    });
    Scene {
        before: notes_and_changes(fixture.folder.path()),
        fixture,
        old: old.into(),
        change,
        after,
    }
}

fn undo_of_a_supersede() -> Scene {
    let Scene { fixture, old, .. } = supersede();
    let verdicts: Vec<_> = old
        .iter()
        .map(|old| Verdict::Superseded(old.memory))
        .collect();
    let new = fixture.create_with("New", "Text", &verdicts);
    let known: Vec<_> = notes_and_changes(fixture.folder.path())
        .into_keys()
        .collect();
    let (_, after) = rehearse(&fixture, |store| {
        assert_eq!(store.undo(new.change).unwrap(), Undone::Restored);
        new.change
    });
    let undo = after.iter().find(|(name, _)| !known.contains(name));
    let undo: ChangeRecord = serde_json::from_slice(undo.unwrap().1.as_ref().unwrap()).unwrap();
    Scene {
        before: notes_and_changes(fixture.folder.path()),
        fixture,
        old,
        change: undo.into_change().unwrap(),
        after,
    }
}

fn decided_doubt() -> Scene {
    let fixture = Fixture::new();
    let old = fixture.create("Old", "Text");
    let new = fixture.create_with("New", "Text", &[Verdict::Disagrees(old.memory)]);
    let doubt = fixture.store.doubts().unwrap().remove(0);
    let (change, after) = rehearse(&fixture, |store| {
        store.decide(&doubt, Decision::KeepOld).unwrap()
    });
    Scene {
        before: notes_and_changes(fixture.folder.path()),
        fixture,
        old: vec![old, new],
        change,
        after,
    }
}

fn accepted_suggestion() -> Scene {
    let fixture = Fixture::new();
    let note = fixture.write("Work/note.md", "One\n");
    let edits = [edit("One", "Two")];
    fixture
        .store
        .suggest(&fixture.access, &note, &edits, None)
        .unwrap();
    let shown = fixture.store.suggestions().unwrap().remove(0).suggestion;
    let (change, after) = rehearse(&fixture, |store| {
        let answered = store
            .accept_suggestion_with_edits(&shown, "Three\n")
            .unwrap();
        let Answered::Applied { change, .. } = answered else {
            panic!("{answered:?}");
        };
        change.unwrap()
    });
    Scene {
        before: notes_and_changes(fixture.folder.path()),
        fixture,
        old: Vec::new(),
        change,
        after,
    }
}

fn accepted_note() -> Scene {
    let fixture = Fixture::new();
    fixture.write("Work/twin.md", "New\n");
    let id = fixture
        .store
        .suggest_note(&fixture.access, &path("Work/new.md"), "New\n", None)
        .unwrap();
    let (change, after) = rehearse(&fixture, |store| {
        let answered = store.accept_suggestion(id).unwrap();
        let Answered::Applied { change, .. } = answered else {
            panic!("{answered:?}");
        };
        change.unwrap()
    });
    Scene {
        before: notes_and_changes(fixture.folder.path()),
        fixture,
        old: Vec::new(),
        change,
        after,
    }
}

impl Scene {
    fn steps(&self) -> usize {
        session::steps(&self.change).count()
    }

    fn die_after(&self, steps: usize) {
        let record = tempfile::NamedTempFile::new().unwrap();
        let change = serde_json::to_vec(&ChangeRecord::from(&self.change)).unwrap();
        fs::write(record.path(), change).unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "store::tests::crashes::process_that_dies"])
            .env(CRASH_VAULT, self.fixture.folder.path())
            .env(CRASH_CHANGE, record.path())
            .env(CRASH_STEPS, steps.to_string())
            .output()
            .unwrap();
        let aborted = cfg!(windows).then_some(STACK_BUFFER_OVERRUN);
        assert_eq!(output.status.code(), aborted, "{output:?}");
    }

    fn files(&self) -> Files {
        notes_and_changes(self.fixture.folder.path())
    }
}

#[test]
fn process_that_dies() {
    let (Ok(root), Ok(change), Ok(steps)) = (
        env::var(CRASH_VAULT),
        env::var(CRASH_CHANGE),
        env::var(CRASH_STEPS),
    ) else {
        return;
    };
    let change: ChangeRecord = serde_json::from_slice(&fs::read(change).unwrap()).unwrap();
    let change = change.into_change().unwrap();
    let (vault, _events) = Vault::open_guest(root).unwrap();
    let session = Session::begin(&vault).unwrap();
    for step in session::steps(&change).take(steps.parse().unwrap()) {
        session.run(&change, step).unwrap();
    }
    std::process::abort();
}

#[test]
fn a_write_is_all_or_nothing_wherever_the_process_dies() {
    for (make, count) in [
        (supersede as fn() -> Scene, 6),
        (undo_of_a_supersede, 6),
        (decided_doubt, 5),
        (accepted_suggestion, 4),
        (accepted_note, 4),
    ] {
        assert_eq!(make().steps(), count);
        for steps in 0..=count {
            dies_after(&make(), steps);
        }
    }
}

fn dies_after(scene: &Scene, steps: usize) {
    scene.die_after(steps);

    let is_note = |(name, _): &(&String, &Option<Vec<u8>>)| {
        ["Memory/", "Work/"]
            .iter()
            .any(|folder| name.starts_with(folder))
    };
    let crashed = scene.files();
    let has_changed_a_note = !crashed
        .iter()
        .filter(is_note)
        .eq(scene.before.iter().filter(is_note));
    let record = format!(".pitaya/memory/changes/{}.json", scene.change.id);
    assert_eq!(has_changed_a_note, steps >= 3);
    assert!(!has_changed_a_note || crashed.contains_key(&record));

    scene.fixture.store.unreviewed().unwrap();
    let expected = if steps >= 3 {
        &scene.after
    } else {
        &scene.before
    };
    assert_eq!(scene.files(), *expected, "after {steps} steps");
    scene.fixture.store.unreviewed().unwrap();
    assert_eq!(scene.files(), *expected);
}

#[test]
fn a_repair_keeps_what_the_person_wrote_after_the_crash() {
    for steps in [2, 3, 4] {
        let scene = supersede();
        scene.die_after(steps);
        let old = &scene.old[0].path;
        let mine = scene.fixture.text(old) + "Mine\n";
        scene.fixture.write(old.as_str(), &mine);
        let new = &scene.change.note.path;
        if steps > 2 {
            let mine = scene.fixture.text(new) + "Mine too\n";
            scene.fixture.write(new.as_str(), &mine);
        }

        scene.fixture.store.unreviewed().unwrap();

        assert!(scene.fixture.text(old).ends_with("Mine\n"));
        let expected = if steps > 2 {
            assert!(scene.fixture.text(new).ends_with("Mine too\n"));
            Status::Superseded
        } else {
            assert!(!scene.fixture.folder.path().join(new.as_str()).exists());
            Status::Active
        };
        for old in &scene.old {
            assert_eq!(scene.fixture.memory(&old.path).status, expected);
        }
    }
}

#[test]
fn turning_the_feature_off_repairs_first() {
    let scene = supersede();
    scene.die_after(3);
    turn_off(&scene.fixture.vault).unwrap();
    let local_state = ".pitaya/local.json";
    let (mut files, mut expected) = (scene.files(), scene.after);
    files.remove(local_state);
    expected.remove(local_state);
    assert_eq!(files, expected);
}
