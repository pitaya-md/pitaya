//! Tests of processes that work in a vault which another process may have open.

use std::{
    collections::BTreeMap,
    env, fs,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;

use crate::{Error, FileName, StatePath, Vault, VaultPath, cache};

const GUEST_VAULT: &str = "PITAYA_TEST_GUEST_VAULT";
const GUEST_NAME: &str = "PITAYA_TEST_GUEST_NAME";

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

fn files(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let location = entry.unwrap().path();
            let name = location.strip_prefix(root).unwrap().display().to_string();
            if location.is_dir() {
                found.insert(name, None);
                folders.push(location);
            } else {
                found.insert(name, Some(fs::read(location).unwrap()));
            }
        }
    }
    found
}

fn recovered(root: &Path) -> Vec<Option<Vec<u8>>> {
    let folder = root.join(".pitaya/recovered");
    if !folder.exists() {
        return Vec::new();
    }
    files(&folder).into_values().collect()
}

#[test]
fn a_guest_creates_nothing_until_it_writes() {
    let folder = tempfile::tempdir().unwrap();
    let error = Vault::open_guest(folder.path()).err().unwrap();
    assert!(matches!(error, Error::NotAFolder(_)));
    assert_eq!(files(folder.path()), BTreeMap::new());

    let (owner, _events) = Vault::open(folder.path()).unwrap();
    owner.create(&path("note.md"), "text").unwrap();
    let before = files(folder.path());
    let (guest, _guest_events) = Vault::open_guest(folder.path()).unwrap();
    assert_eq!(&*guest.read(&path("note.md")).unwrap().text, "text");
    assert!(guest.snapshot().contains(&path("note.md")));
    drop(guest);
    assert_eq!(files(folder.path()), before);
}

#[test]
fn processes_that_write_one_note_at_once_lose_nothing() {
    const WRITES: usize = 40;
    let add_line = |vault: &Vault, line: &str| {
        let mut conflicts = 0;
        loop {
            let note = vault.read(&path("shared.md")).unwrap();
            let text = format!("{}{line}\n", note.text);
            match vault.edit(&note.path, note.revision, &text) {
                Ok(_) => return conflicts,
                Err(Error::Conflict { .. }) => conflicts += 1,
                Err(error) => panic!("{error}"),
            }
        }
    };
    if let (Ok(root), Ok(name)) = (env::var(GUEST_VAULT), env::var(GUEST_NAME)) {
        let (guest, _events) = Vault::open_guest(root).unwrap();
        for number in 0..WRITES {
            add_line(&guest, &format!("{name} {number}"));
        }
        return;
    }

    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("shared.md"), "").unwrap();
    drop(Vault::open(folder.path()).unwrap());
    let guests = ["a", "b", "c"].map(|name| {
        Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "guest_tests::processes_that_write_one_note_at_once_lose_nothing",
            ])
            .env(GUEST_VAULT, folder.path())
            .env(GUEST_NAME, name)
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    });
    let mut conflicts = 0;
    for round in 0..WRITES / 10 {
        let (owner, _events) = Vault::open(folder.path()).unwrap();
        for number in 0..10 {
            conflicts += add_line(&owner, &format!("owner {}", round * 10 + number));
        }
    }
    for mut guest in guests {
        assert!(guest.wait().unwrap().success());
    }

    let text = fs::read_to_string(folder.path().join("shared.md")).unwrap();
    let mut lines: Vec<_> = text.lines().map(str::to_owned).collect();
    lines.sort_unstable();
    let mut expected: Vec<_> = ["a", "b", "c", "owner"]
        .iter()
        .flat_map(|name| (0..WRITES).map(move |number| format!("{name} {number}")))
        .collect();
    expected.sort_unstable();
    assert_eq!(lines, expected);
    assert!(conflicts > 0, "the processes never met");
    assert_eq!(recovered(folder.path()), []);
}

#[test]
fn only_the_next_owner_recovers_what_a_dead_guest_left() {
    let folder = tempfile::tempdir().unwrap();
    drop(Vault::open(folder.path()).unwrap());
    let guests = folder.path().join(".pitaya/cache/guests");
    let left = guests.join("dead.0-created-for-another-text");
    fs::create_dir(&guests).unwrap();
    fs::write(&left, "theirs").unwrap();

    let (guest, _events) = Vault::open_guest(folder.path()).unwrap();
    guest.create(&path("note.md"), "text").unwrap();
    assert_eq!(fs::read_to_string(&left).unwrap(), "theirs");
    assert_eq!(recovered(folder.path()), []);

    let (owner, _owner_events) = Vault::open(folder.path()).unwrap();
    assert_eq!(recovered(folder.path()), [Some(b"theirs".to_vec())]);
    assert!(!guests.exists());

    let note = guest.read(&path("note.md")).unwrap();
    guest.edit(&note.path, note.revision, "newer").unwrap();
    drop(owner);
    guest.create(&path("other.md"), "").unwrap();
}

#[test]
fn an_owner_leaves_the_files_of_a_writing_guest_alone() {
    let folder = tempfile::tempdir().unwrap();
    drop(Vault::open(folder.path()).unwrap());
    let guests = folder.path().join(".pitaya/cache/guests");
    let presence = cache::share_lock_file(&cache::lock_path(&guests)).unwrap();
    fs::create_dir(&guests).unwrap();
    fs::write(guests.join("live.0-half-written"), "ha").unwrap();
    let before = files(&guests);

    let (owner, _events) = Vault::open(folder.path()).unwrap();
    owner.create(&path("note.md"), "text").unwrap();
    assert_eq!(files(&guests), before);
    drop(presence);
}

#[test]
fn a_cache_lock_has_one_holder_even_when_the_cache_is_removed() {
    let folder = tempfile::tempdir().unwrap();
    let (owner, _events) = Vault::open(folder.path()).unwrap();
    let (guest, _guest_events) = Vault::open_guest(folder.path()).unwrap();
    let name = FileName::parse("feature").unwrap();
    let before = files(folder.path());
    owner.remove_cache(&name).unwrap();
    assert_eq!(files(folder.path()), before);

    let held = owner.lock_cache(&name).unwrap();
    owner
        .create(&path(".pitaya/cache/feature/index.json"), "{}")
        .unwrap();
    thread::scope(|scope| {
        let (sender, finished) = mpsc::channel();
        let name = &name;
        scope.spawn(move || {
            guest.remove_cache(name).unwrap();
            sender.send(()).unwrap();
        });
        assert!(finished.recv_timeout(Duration::from_millis(100)).is_err());
        drop(held);
        finished.recv().unwrap();
    });
    assert_eq!(files(folder.path()), before);

    let reserved = owner.lock_cache(&FileName::parse("vault").unwrap());
    assert!(matches!(reserved, Err(Error::Reserved(_))));
}

#[test]
fn state_files_are_listed_and_removed() {
    let folder = tempfile::tempdir().unwrap();
    let (vault, _events) = Vault::open(folder.path()).unwrap();
    let items = path(".pitaya/feature/items");
    assert_eq!(vault.state_files(&items).unwrap(), []);
    let state = StatePath::parse("feature/items/one.json").unwrap();
    vault.create(state.as_vault_path(), "{}").unwrap();
    vault
        .create(&path(".pitaya/feature/items/two.txt"), "")
        .unwrap();
    vault.create(&path("notes/three.json"), "{}").unwrap();

    assert_eq!(vault.state_files(&items).unwrap(), vec![state.clone()]);
    assert_eq!(vault.state_files(&path("notes")).unwrap(), []);
    vault.remove_state(&state).unwrap();
    vault.remove_state(&state).unwrap();
    assert_eq!(vault.state_files(&items).unwrap(), []);
}
