//! The app and several agents work on one vault, each in its own process.

use std::{
    env,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;

use super::*;

const VAULT: &str = "PITAYA_TEST_AGENT_VAULT";
const NAME: &str = "PITAYA_TEST_AGENT_NAME";
const SHARED: &str = "PITAYA_TEST_AGENT_SHARED";
const UPDATES: usize = 12;
const CREATES: usize = 5;

fn start(test: &str, root: &Path, name: &str, shared: &str) -> Child {
    Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("store::tests::processes::{test}")])
        .env(VAULT, root)
        .env(NAME, name)
        .env(SHARED, shared)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn agent_process() -> Option<(Store, Vault, String, String)> {
    let root = env::var(VAULT).ok()?;
    let (vault, _events) = Vault::open_guest(root).unwrap();
    let name = env::var(NAME).unwrap();
    Some((
        Store::new(vault.clone()),
        vault,
        name,
        env::var(SHARED).unwrap(),
    ))
}

fn is_conflict<T>(result: &Result<T>) -> bool {
    matches!(
        result,
        Err(StoreError::Vault(vault::Error::Conflict { .. }))
    )
}

#[test]
fn an_agent_that_adds_lines() {
    let Some((store, vault, name, shared)) = agent_process() else {
        return;
    };
    let access = access_of(&vault, &name);
    let shared = MemoryId::parse(&shared).unwrap();
    for number in 0..UPDATES {
        let edits = [edit("END", &format!("{name} {number}\nEND"))];
        loop {
            let updated = store.update(&access, shared, &edits);
            if !is_conflict(&updated) {
                updated.unwrap();
                break;
            }
        }
        if number < CREATES {
            let memory = new_memory("Same title", &format!("{name} {number}"));
            store.create(&access, &memory, &[], &[]).unwrap();
        }
    }
}

#[test]
fn the_app_and_several_agents_lose_nothing() {
    let fixture = Fixture::new();
    let shared = fixture.create("Shared", "START\nEND");
    let names = ["a", "b", "c"];
    let agents = names.map(|name| {
        let shared = shared.memory.to_string();
        start(
            "an_agent_that_adds_lines",
            fixture.folder.path(),
            name,
            &shared,
        )
    });
    for number in 0..UPDATES {
        loop {
            let note = fixture.vault.read(&shared.path).unwrap();
            let text = note
                .text
                .replace("START\n", &format!("START\nperson {number}\n"));
            match fixture.vault.edit(&note.path, note.revision, &text) {
                Err(vault::Error::Conflict { .. }) => {}
                saved => {
                    let accepted = fixture.store.accept(&shared.path, saved.unwrap().revision);
                    assert!(accepted.is_ok() || is_conflict(&accepted), "{accepted:?}");
                    break;
                }
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    for mut agent in agents {
        assert!(agent.wait().unwrap().success());
    }

    let text = fixture.text(&shared.path);
    let mut lines: Vec<_> = text
        .lines()
        .skip_while(|line| *line != "START")
        .skip(1)
        .take_while(|line| *line != "END")
        .map(str::to_owned)
        .collect();
    lines.sort_unstable();
    let mut expected: Vec<_> = names
        .iter()
        .chain(&["person"])
        .flat_map(|name| (0..UPDATES).map(move |number| format!("{name} {number}")))
        .collect();
    expected.sort_unstable();
    assert_eq!(lines, expected);

    let changes = fixture.changes();
    assert_eq!(changes.len(), 1 + names.len() * (UPDATES + CREATES));
    for change in &changes {
        if change["action"] == "create" {
            let note = &change["notes"][0];
            let path = path(note["path"].as_str().unwrap());
            if path != shared.path {
                assert_eq!(fixture.text(&path), note["after"].as_str().unwrap());
            }
        }
    }
    let waiting = fixture.store.unreviewed().unwrap();
    let created = waiting.iter().filter(|memory| memory.path != shared.path);
    assert_eq!(created.count(), names.len() * CREATES);
}

#[test]
fn an_agent_that_goes_on() {
    let Some((store, vault, name, last)) = agent_process() else {
        return;
    };
    let mut last = MemoryId::parse(&last).unwrap();
    let mut access = access_of(&vault, &name);
    for number in 0..500 {
        if number > 0 && number % MAX_WRITES_PER_MINUTE == 0 {
            access = access_of(&vault, &format!("{name}-{number}"));
        }
        let memory = new_memory(&format!("{name} {number}"), "Text");
        let verdicts = [Verdict::Superseded(last)];
        last = store
            .create(&access, &memory, &[], &verdicts)
            .unwrap()
            .memory;
    }
}

#[test]
fn an_agent_killed_at_any_moment_leaves_one_active_memory() {
    let fixture = Fixture::new();
    let mut last = fixture.create("First", "Text").memory;
    for round in 0..15 {
        let written = fixture.changes().len();
        let mut agent = start(
            "an_agent_that_goes_on",
            fixture.folder.path(),
            &format!("round-{round}"),
            &last.to_string(),
        );
        while fixture.changes().len() == written {
            assert_eq!(agent.try_wait().unwrap(), None, "the agent ended");
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(round * 7));
        agent.kill().unwrap();
        agent.wait().unwrap();

        let memories = fixture.store.unreviewed().unwrap();
        let active: Vec<_> = memories
            .iter()
            .filter(|memory| memory.memory.status == Status::Active)
            .collect();
        assert_eq!(active.len(), 1, "round {round}");
        assert_eq!(fixture.changes().len(), memories.len());
        for memory in &memories {
            let change = memory.changes.last().unwrap();
            let note = change
                .notes()
                .find(|note| note.memory == Some(memory.memory.id))
                .unwrap();
            assert_eq!(note.after.as_ref(), Some(&memory.text));
        }
        last = active[0].memory.id;
    }
}
