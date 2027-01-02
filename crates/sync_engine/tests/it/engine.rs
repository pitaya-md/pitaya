use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Cursor,
    slice,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;
use rusqlite::Connection;
use secrets::{MemorySecrets, Password, SecretStore};
use sync::{
    Access, AccessLevel, AccessRule, IdentityKey, PathRule, Principal, RuleEntry, SyncPreferences,
    VaultKey,
};
use sync_client::{
    Method, Request, Response, RunStart, Transport, TransportError, VaultFiles, VaultKeyAccess,
};
use sync_engine::{
    Activity, ActivityKind, Engine, EngineOptions, NoOpenNotes, OpenNotes, Phase, Problem,
    Resolution, ServerHistory, Undone, link, undo_runs,
};
use sync_test_server::{Faults, Rules, TestServer};
use vault::{Revision, Vault, VaultPath};

use crate::world::{
    Device, MEMBER, OWNER, PASSWORD, SERVER, World, client, place, session, vault_id,
};

const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

fn pair(world: &World) -> [Device; 2] {
    [world.device(0), world.device(1)]
}

fn recovered(device: &Device) -> Vec<String> {
    let items = device.vault().recovered().unwrap();
    items
        .iter()
        .map(|item| device.vault().read_recovered(&item.id).unwrap())
        .map(|text| String::from_utf8(text).unwrap())
        .collect()
}

fn limited(base: AccessLevel, rules: &[(&str, AccessLevel)]) -> Access {
    let rules = rules.iter().map(|(path, level)| AccessRule {
        path: (*path).to_owned(),
        level: *level,
    });
    Access::Limited {
        base,
        rules: rules.collect(),
    }
}

#[test]
fn both_versions_of_a_contested_line_wait_for_a_person() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "start\nmiddle\nend\n");
    world.settle(&mut devices);

    devices[0].write("note.md", "start\nfrom one\nend\n");
    devices[1].write("note.md", "start\nfrom two\nend\n");
    world.settle(&mut devices);

    let undecided = usize::from(devices[0].engine().conflicts().is_empty());
    let other = 1 - undecided;
    assert_eq!(devices[undecided].engine().conflicts(), [place("note.md")]);
    assert!(devices[other].engine().conflicts().is_empty());
    let text = devices[undecided].text("note.md");
    assert!(text.contains("from one") && text.contains("from two"));
    assert!(!devices[0].remote_tree()["note.md"].contains("<<<<<<<"));

    devices[other].write(
        "note.md",
        &format!("{}more\n", devices[other].text("note.md")),
    );
    world.settle(&mut devices);
    assert_eq!(devices[undecided].text("note.md"), text);

    let engine = devices[undecided].engine();
    engine
        .resolve(&place("note.md"), Resolution::KeepLocal)
        .unwrap();
    world.settle(&mut devices);
    let kept = ["one", "two"][undecided];
    let expected = format!("start\nfrom {kept}\nend\nmore\n");
    assert_eq!(devices[0].text("note.md"), expected);
    assert_eq!(devices[1].text("note.md"), expected);
}

struct Unsaved(Arc<Mutex<BTreeSet<VaultPath>>>);

impl OpenNotes for Unsaved {
    fn has_unsaved(&self, note: &VaultPath) -> bool {
        self.0.lock().unwrap().contains(note)
    }

    fn save(&self, _: &VaultPath) {}

    fn has_reached_others(&self, _: &VaultPath, _: Revision) -> bool {
        true
    }
}

#[test]
fn a_note_with_unsaved_text_is_left_alone_until_it_is_saved() {
    let world = World::new();
    let mut devices = pair(&world);
    let unsaved = Arc::new(Mutex::new(BTreeSet::from([place("note.md")])));
    let shared = unsaved.clone();
    devices[1].notes = Arc::new(move || Box::new(Unsaved(shared.clone())));
    devices[0].write("note.md", "one\n");
    devices[1].write("note.md", "one\n");
    world.settle(&mut devices);
    devices[0].write("note.md", "one\ntwo\n");
    for _ in 0..5 {
        world.wait(31);
        devices.iter_mut().for_each(|device| _ = device.tick());
    }
    assert_eq!(devices[1].text("note.md"), "one\n");
    assert_eq!(devices[1].engine().status().waiting[0].path, "note.md");

    devices[0].delete("note.md");
    for _ in 0..5 {
        world.wait(31);
        devices.iter_mut().for_each(|device| _ = device.tick());
    }
    assert_eq!(devices[1].text("note.md"), "one\n");

    unsaved.lock().unwrap().clear();
    devices[1].write("note.md", "zero\none\n");
    world.settle(&mut devices);
    assert!(devices[1].text("note.md").contains("zero"));
    assert_eq!(devices[0].tree(), devices[1].tree());
}

#[test]
fn unsaved_text_is_left_alone_although_the_note_just_got_another_name() {
    let world = World::new();
    let mut devices = pair(&world);
    let unsaved = Arc::new(Mutex::new(BTreeSet::new()));
    let shared = unsaved.clone();
    devices[1].notes = Arc::new(move || Box::new(Unsaved(shared.clone())));
    devices[0].write("old.md", "one\n");
    world.settle(&mut devices);
    unsaved.lock().unwrap().insert(place("old.md"));
    devices[0].rename("old.md", "new.md");
    devices[0].write("new.md", "one\ntwo\n");
    for _ in 0..5 {
        world.wait(31);
        devices.iter_mut().for_each(|device| _ = device.tick());
    }
    assert_eq!(devices[1].text("new.md"), "one\n");

    unsaved.lock().unwrap().clear();
    devices[1].write("new.md", "zero\none\n");
    world.settle(&mut devices);
    assert_eq!(devices[0].text("new.md"), "zero\none\ntwo\n");
    assert_eq!(devices[0].tree(), devices[1].tree());
}

#[test]
fn a_vault_folder_that_is_gone_deletes_nothing_on_the_server() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].write("a.md", "a");
    devices[0].write("folder/b.md", "b");
    world.settle(&mut devices);
    let everything = devices[0].remote_tree();
    let [device] = &mut devices;

    fs::remove_file(device.root().join(".pitaya/vault.json")).unwrap();
    fs::remove_file(device.root().join("a.md")).unwrap();
    fs::remove_dir_all(device.root().join("folder")).unwrap();
    for _ in 0..20 {
        world.wait(60);
        device.tick();
    }
    let phase = device.engine().status().phase;
    assert!(matches!(
        phase,
        Phase::Interrupted {
            problem: Problem::VaultLost,
            ..
        }
    ));
    assert_eq!(device.remote_tree(), everything);
}

#[test]
fn a_member_who_may_only_read_keeps_the_own_text_among_the_recovered() {
    let world = World::new();
    let rules = limited(AccessLevel::View, &[("shared/", AccessLevel::Edit)]);
    world.server.set_access(&vault_id(), MEMBER, rules);
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("note.md", "theirs");
    devices[0].write("shared/note.md", "theirs\n");
    world.settle(&mut devices);

    devices[1].write("note.md", "my words");
    devices[1].write("own.md", "only here");
    devices[1].write("shared/note.md", "theirs\nmine\n");
    world.settle(&mut devices);

    assert_eq!(devices[1].text("note.md"), "theirs");
    assert_eq!(recovered(&devices[1]), ["my words"]);
    assert_eq!(devices[1].text("own.md"), "only here");
    assert_eq!(devices[0].text("shared/note.md"), "theirs\nmine\n");
    assert!(!devices[0].remote_tree().contains_key("own.md"));

    devices[1].delete("note.md");
    world.settle(&mut devices);
    assert_eq!(devices[1].text("note.md"), "theirs");
}

#[test]
fn losing_access_deletes_nothing_on_the_server() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("note.md", "one");
    devices[0].write("private/note.md", "two");
    world.settle(&mut devices);
    let everything = devices[0].tree();
    let rules = limited(AccessLevel::Edit, &[("private/", AccessLevel::None)]);
    world.server.set_access(&vault_id(), MEMBER, rules);
    devices[1].write("private/note.md", "two, not sent yet");
    devices[1].write("private/new.md", "not sent either");
    world.wait(11 * 60);
    world.settle(&mut devices);
    devices[1].restart();
    world.wait(25 * 60 * 60);
    world.settle(&mut devices);
    assert_eq!(devices[0].tree(), everything);
    assert_eq!(devices[0].remote_tree(), everything);
    let mut kept = everything.clone();
    kept.remove("private/note.md");
    kept.insert("private/new.md".into(), "not sent either".into());
    assert_eq!(devices[1].tree(), kept);

    devices[1].delete("private/new.md");
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree(), everything);
}

#[test]
fn the_rule_of_a_folder_follows_its_new_name() {
    let world = World::new();
    let mut devices = [world.device(0)];
    let files = 120;
    for number in 0..files {
        devices[0].write(&format!("Secret/{number}.md"), &format!("note {number}"));
    }
    world.settle(&mut devices);
    let client = devices[0].client.clone();
    client
        .change_path_rule(&vault_id(), "Secret/", |rule| rule.restricted = true)
        .unwrap();
    let is_closed = |path: &str| {
        let rules = world.server.path_rules(&vault_id());
        rules
            .iter()
            .any(|rule| rule.path == path && rule.restricted)
    };

    devices[0].rename("Secret", "Private");
    devices[0].tick();
    devices[0].write("Private/new.md", "new");
    devices[0].tick();
    world.wait(2);
    for number in 0..files {
        let text = format!("another note {number}");
        devices[0].write(&format!("Private/{number}.md"), &text);
    }
    world.settle(&mut devices);
    assert!(is_closed("Private/"));

    let root = devices[0].root().to_owned();
    fs::rename(root.join("Private"), root.join("Closed")).unwrap();
    fs::write(root.join("Closed/0 new.md"), "new too").unwrap();
    devices[0].vault().refresh(&VaultPath::root()).unwrap();
    world.settle(&mut devices);
    assert!(is_closed("Closed/"));
    assert_eq!(devices[0].remote_tree(), devices[0].tree());
}

#[test]
fn a_rename_that_fails_holds_nothing_else_up() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    for name in ["one", "two", "three", "moved"] {
        devices[1].write(&format!("{name}.md"), name);
    }
    world.settle(&mut devices);

    let [other, member] = &mut devices;
    other.write("taken.md", "taken there");
    world.settle(std::slice::from_mut(other));
    let rules = limited(AccessLevel::Edit, &[("closed/", AccessLevel::View)]);
    world.server.set_access(&vault_id(), MEMBER, rules);
    member.rename("two.md", "last.md");
    member.rename("one.md", "two.md");
    member.rename("three.md", "taken.md");
    member.vault().create_folder(&place("closed")).unwrap();
    member.rename("moved.md", "closed/moved.md");
    member.write("a new note.md", "new");
    world.settle(&mut devices);

    let remote = devices[0].remote_tree();
    assert_eq!(remote["a new note.md"], "new");
    assert_eq!(remote["last.md"], "two");
    assert_eq!(remote["two.md"], "one");
    assert!(!remote.contains_key("one.md"));
    assert!(!remote.contains_key("closed/moved.md"));
    assert_eq!(devices[1].text("closed/moved.md"), "moved");
    assert_eq!(devices[1].engine().conflicts(), [place("taken.md")]);
    let both = devices[1].text("taken.md");
    assert!(both.contains("taken there") && both.contains("three"));
    let history = ServerHistory::new(devices[0].files());
    assert!(history.versions(&place("last.md")).unwrap().len() > 1);
}

#[test]
fn a_note_that_moves_out_of_sync_is_no_rename() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].preferences.excluded_paths = vec!["Private".to_owned()];
    devices[0].write("note.md", "text");
    world.settle(&mut devices);
    let root = devices[0].root().to_owned();
    fs::create_dir(root.join("Private")).unwrap();
    fs::rename(root.join("note.md"), root.join("Private/note.md")).unwrap();
    devices[0].vault().refresh(&VaultPath::root()).unwrap();
    devices[0].write("other.md", "other");
    world.settle(&mut devices);
    assert_eq!(devices[0].text("Private/note.md"), "text");
    let remote = devices[0].remote_tree();
    assert_eq!(remote.keys().collect::<Vec<_>>(), ["other.md"]);
    assert!(!devices[0].engine().is_renaming());
}

/// The server moves the comments of a note with it when an agent renames the note there.
#[test]
fn a_note_that_an_agent_moves_brings_its_comments() {
    let world = World::new();
    let mut devices = pair(&world);
    let (old, new) = (
        ".pitaya/comments/note.md.json",
        ".pitaya/comments/In/new.md.json",
    );
    devices[0].write("note.md", "one");
    devices[0].write(old, "{}");
    world.settle(&mut devices);
    let agent = world.device(2).files();
    for (from, to) in [("note.md", "In/new.md"), (old, new)] {
        agent
            .rename(&from.parse().unwrap(), &to.parse().unwrap(), Some(1))
            .unwrap();
    }
    world.settle(&mut devices);
    let expected = BTreeMap::from([
        (new.to_owned(), "{}".to_owned()),
        ("In/new.md".to_owned(), "one".to_owned()),
    ]);
    assert_eq!(devices[0].remote_tree(), expected);
    for device in &devices {
        assert_eq!(device.text("In/new.md"), "one");
        assert_eq!(device.text(new), "{}");
        assert!(!device.root().join("note.md").exists());
        assert!(!device.root().join(old).exists());
    }
}

#[test]
fn an_agent_is_taken_out_of_a_note_that_people_went_on_writing() {
    let world = World::new();
    let mut devices = pair(&world);
    let agent = world.device(2).files();
    let write = |text: &str| {
        let path: sync::SyncPath = "note.md".parse().unwrap();
        let base = agent.info(&path).unwrap().unwrap().version;
        agent.upload(&path, text.as_bytes(), Some(base)).unwrap();
    };
    devices[0].write("note.md", "one\n\ntwo\n\nthree\n\nfour\n");
    world.settle(&mut devices);
    write("one, agent\n\ntwo\n\nthree\n\nfour\n");
    world.settle(&mut devices);
    devices[1].write("note.md", "one, agent\n\ntwo, person\n\nthree\n\nfour\n");
    world.settle(&mut devices);
    write("one, agent\n\ntwo, person\n\nthree, agent\n\nfour\n");
    world.settle(&mut devices);

    let history = ServerHistory::new(devices[0].files());
    let access = agent.client().device_id().unwrap().to_string();
    let changes = history.agent_changes(&access).unwrap();
    assert_eq!(changes.len(), 1);
    let runs = history.agent_runs(&changes[0]).unwrap().unwrap();
    let now = devices[0].text("note.md");
    let Undone::Text(text) = undo_runs(&changes[0].path, now.as_bytes(), &runs) else {
        panic!("a person has to look at it");
    };
    devices[0].write("note.md", str::from_utf8(&text).unwrap());
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(
            device.text("note.md"),
            "one\n\ntwo, person\n\nthree\n\nfour\n"
        );
    }

    let mut unknown = changes[0].clone();
    unknown.runs[1].start = RunStart::Unknown;
    assert_eq!(history.agent_runs(&unknown).unwrap(), None);
}

#[test]
fn an_excluded_note_changes_nowhere_else() {
    let world = World::new();
    let mut devices = pair(&world);
    let comments = ".pitaya/comments/note.md.json";
    let folder = devices[0].root().join(".pitaya/comments");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("note.md.json"), "{}").unwrap();
    devices[0].write("note.md", "one");
    world.settle(&mut devices);
    assert_eq!(devices[1].text(comments), "{}");

    let mut preferences = SyncPreferences::default();
    preferences.exclude("note.md", false);
    devices[0].engine().set_preferences(preferences).unwrap();
    devices[0].write("note.md", "two");
    fs::remove_file(folder.join("note.md.json")).unwrap();
    world.settle(&mut devices);
    assert_eq!(devices[1].text("note.md"), "one");
    assert_eq!(devices[1].text(comments), "{}");
    devices[0].delete("note.md");
    devices[1].write("note.md", "three");
    world.settle(&mut devices);
    assert!(!devices[0].root().join("note.md").exists());
    assert_eq!(devices[1].text("note.md"), "three");
}

#[test]
fn a_folder_goes_with_the_last_file_that_leaves_it_on_another_device() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("Work/Deep/a.md", "a");
    devices[0].write("Work/b.md", "b");
    devices[0].write("Kept/c.md", "c");
    world.settle(&mut devices);
    let vault = devices[1].vault();
    vault.create_folder(&place("Mine")).unwrap();
    vault.create_folder(&place("Kept/Mine")).unwrap();
    let folders = |device: &Device| -> Vec<String> {
        let snapshot = device.vault().snapshot();
        let folders = snapshot.entries().filter(|entry| entry.is_folder());
        folders.map(|entry| entry.path().to_string()).collect()
    };

    devices[0]
        .vault()
        .rename(&place("Work"), &place("Job"))
        .unwrap();
    devices[0].delete("Kept/c.md");
    world.settle(&mut devices);
    let mut expected = ["Job", "Job/Deep", "Kept", "Kept/Mine", "Mine"].to_vec();
    assert_eq!(folders(&devices[1]), expected);

    devices[0].vault().delete(&place("Job")).unwrap();
    world.settle(&mut devices);
    expected.drain(..2);
    assert_eq!(folders(&devices[1]), expected);
}

/// Another program may save the conflict with the line ends of Windows.
#[test]
fn a_conflict_with_other_line_ends_still_waits_for_a_person() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("a.md", "one\n");
    world.settle(&mut devices);
    devices[0].write("a.md", "mine\n");
    devices[1].write("a.md", "theirs\n");
    world.settle(&mut devices);
    let holder = devices
        .iter()
        .position(|device| device.text("a.md").contains("<<<<<<<"))
        .unwrap();
    let text = devices[holder].text("a.md").replace('\n', "\r\n");
    devices[holder].write("a.md", &text);
    world.settle(&mut devices);
    assert!(!devices[holder].remote_tree()["a.md"].contains("<<<<<<<"));
}

#[test]
fn an_excluded_folder_that_is_renamed_is_deleted_nowhere() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("Work/Private/a.md", "a");
    world.settle(&mut devices);
    let mut preferences = SyncPreferences::default();
    preferences.exclude("Work/Private", true);
    devices[0].engine().set_preferences(preferences).unwrap();
    devices[0].write("Work/Private/new.md", "new");
    let rename = |device: &Device, from: &str, to: &str| {
        device.vault().rename(&place(from), &place(to)).unwrap();
    };
    rename(&devices[0], "Work", "Job");
    world.settle(&mut devices);
    assert_eq!(devices[1].text("Work/Private/a.md"), "a");
    assert_eq!(devices[0].text("Job/Private/new.md"), "new");
    let remote = devices[0].remote_tree();
    assert_eq!(remote.keys().collect::<Vec<_>>(), ["Work/Private/a.md"]);

    devices[0]
        .engine()
        .set_preferences(SyncPreferences::default())
        .unwrap();
    world.settle(&mut devices);
    rename(&devices[0], "Work", "Old");
    rename(&devices[0], "Job", "Work");
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("Old/Private/a.md"), "a");
        assert_eq!(device.text("Work/Private/a.md"), "a");
        assert_eq!(device.text("Work/Private/new.md"), "new");
    }
}

#[test]
fn a_rename_that_was_not_heard_of_sends_nothing_excluded() {
    let world = World::new();
    let mut devices = [world.device(0)];
    let mut excluded = SyncPreferences::default();
    excluded.exclude("Private", true);
    devices[0].preferences = excluded.clone();
    devices[0].write("Private/a.md", "a");
    world.settle(&mut devices);
    devices[0]
        .vault()
        .rename(&place("Private"), &place("Diary"))
        .unwrap();
    devices[0].engine().sync_now();
    devices[0].engine().set_preferences(excluded).unwrap();
    for _ in 0..10 {
        devices[0].engine().tick();
        world.wait(5);
    }
    assert!(devices[0].remote_tree().is_empty());
    world.settle(&mut devices);
    assert!(devices[0].remote_tree().is_empty());
}

#[test]
fn a_note_that_the_app_changed_while_its_vault_was_closed_syncs() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\n\ntwo\n\nthree\n");
    world.settle(&mut devices);
    devices[0].close();
    let (guest, _events) = Vault::open_guest(devices[0].root()).unwrap();
    let note = guest.read(&place("note.md")).unwrap();
    guest
        .edit(&note.path, note.revision, "ONE\n\ntwo\n\nthree\n")
        .unwrap();
    devices[1].write("note.md", "one\n\ntwo\n\nTHREE\n");
    world.settle(&mut devices[1..]);
    devices[0].reopen();
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.tree().len(), 1);
        assert_eq!(device.text("note.md"), "ONE\n\ntwo\n\nTHREE\n");
    }
}

#[test]
fn a_note_that_changed_on_both_sides_while_excluded_keeps_both_texts() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\n\ntwo\n\nthree\n");
    world.settle(&mut devices);
    let mut preferences = SyncPreferences::default();
    preferences.exclude("note.md", false);
    devices[0].engine().set_preferences(preferences).unwrap();
    devices[0].write("note.md", "ONE\n\ntwo\n\nthree\n");
    devices[1].write("note.md", "one\n\ntwo\n\nTHREE\n");
    world.settle(&mut devices);
    assert_eq!(devices[1].text("note.md"), "one\n\ntwo\n\nTHREE\n");
    devices[0]
        .engine()
        .set_preferences(SyncPreferences::default())
        .unwrap();
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("note.md"), "ONE\n\ntwo\n\nTHREE\n");
    }
}

#[test]
fn a_note_that_was_deleted_while_excluded_comes_back() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one");
    world.settle(&mut devices);
    let mut preferences = SyncPreferences::default();
    preferences.exclude("note.md", false);
    devices[0].engine().set_preferences(preferences).unwrap();
    devices[0].delete("note.md");
    devices[0]
        .engine()
        .set_preferences(SyncPreferences::default())
        .unwrap();
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("note.md"), "one");
    }
}

#[test]
fn a_note_that_was_deleted_while_excluded_and_without_sync_comes_back() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one");
    world.settle(&mut devices);
    devices[0].engine = None;
    let mut preferences = SyncPreferences::default();
    preferences.exclude("note.md", false);
    link::set_preferences(devices[0].vault(), &preferences).unwrap();
    devices[0].delete("note.md");
    link::set_preferences(devices[0].vault(), &SyncPreferences::default()).unwrap();
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("note.md"), "one");
    }
}

#[test]
fn a_server_that_forgets_a_key_is_not_asked_without_a_pause() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].write("note.md", "text");
    world.settle(&mut devices);
    let member = world.stranger();
    let password = Password::new(PASSWORD.to_owned());
    let account = member
        .register("eve@example.org", &password, "Eve")
        .unwrap();
    let (invite, _) = world
        .server
        .invite(&vault_id(), "eve@example.org", "editor", "");
    member.accept_invite(&invite).unwrap();
    let members = member.overview(&vault_id()).unwrap().members.items;
    let eve = members
        .iter()
        .find(|member| member.user_id == account.account.user_id)
        .unwrap();
    let key = eve.public_key.unwrap().to_string();
    world.server.forget_requests();
    for _ in 0..20 {
        devices[0].engine().people_changed();
        devices[0].tick();
        world.server.replace_public_key("eve@example.org", &key);
    }
    let requests = world.server.requests();
    let shared = requests
        .iter()
        .filter(|request| request.target.contains("/keys/"));
    assert_eq!(shared.count(), 1);
}

#[test]
fn files_sync_although_the_known_keys_cannot_be_read() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].write("note.md", "one");
    world.settle(&mut devices);
    devices[0].close();
    let state = Connection::open(devices[0].root().join(".pitaya/sync.db")).unwrap();
    state
        .execute_batch("DROP TABLE memberKeyPins; CREATE TABLE memberKeyPins (member TEXT);")
        .unwrap();
    drop(state);
    devices[0].reopen();
    devices[0].write("note.md", "two");
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree()["note.md"], "two");
}

#[test]
fn a_name_that_is_not_nfc_on_the_server_is_neither_applied_nor_doubled() {
    let world = World::new();
    let mut devices = [world.device(0)];
    let decomposed = "caf\u{65}\u{301}.md";
    let files = devices[0].files();
    let path = decomposed.parse().unwrap();
    files.upload(&path, b"from an old client", None).unwrap();
    devices[0].write("caf\u{e9}.md", "from here");
    devices[0].write("other.md", "other");
    world.settle(&mut devices);

    let remote = devices[0].remote_tree();
    assert_eq!(remote.keys().collect::<Vec<_>>(), [decomposed, "other.md"]);
    assert_eq!(remote[decomposed], "from an old client");
    assert_eq!(devices[0].text("caf\u{e9}.md"), "from here");

    files.delete(&path, None).unwrap();
    world.settle(&mut devices);
    devices[0].write("caf\u{e9}.md", "from here again");
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree()["caf\u{e9}.md"], "from here again");
}

#[test]
fn a_server_that_went_back_to_a_backup_gets_the_newer_text_again() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\n");
    devices[0].write("other.md", "old\n");
    devices[0].write("deleted.md", "old\n");
    world.settle(&mut devices);
    devices[1].delete("deleted.md");
    world.settle(&mut devices);
    let backup = world.server.fork(world.clock.clone());

    devices[0].write("note.md", "one\ntwo\n");
    devices[1].write("new.md", "new\n");
    world.settle(&mut devices);
    devices[1].write("note.md", "one\ntwo\nthree\n");
    world.settle(&mut devices);
    let latest = devices[0].tree();

    world.server.go_back_to(&backup);
    devices[0].write("note.md", "one\ntwo\nthree\nfour\n");
    world.settle(&mut devices);
    for device in &mut devices {
        device.restart();
    }
    world.wait(60);
    world.settle(&mut devices);
    let expected = latest
        .into_iter()
        .map(|(path, text)| match path.as_str() {
            "note.md" => (path, format!("{text}four\n")),
            _ => (path, text),
        })
        .collect();
    assert_eq!(devices[0].tree(), expected);
    assert_eq!(devices[1].tree(), expected);
    assert_eq!(devices[0].remote_tree(), expected);
}

/// New events take the numbers of those that the backup lacks, so the number alone tells nothing.
#[test]
fn a_restored_server_that_goes_on_gets_back_what_it_lacks() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\n");
    devices[0].write("deleted.md", "old\n");
    world.settle(&mut devices);
    let backup = world.server.fork(world.clock.clone());
    devices[0].write("new.md", "new\n");
    devices[1].write("note.md", "one\ntwo\n");
    devices[1].delete("deleted.md");
    world.settle(&mut devices);

    world.server.go_back_to(&backup);
    let mut third = world.device(2);
    for number in 0..6 {
        third.write("other.md", &format!("text {number}\n"));
        world.settle(slice::from_mut(&mut third));
    }
    world.wait(60);
    world.settle(&mut devices);
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("new.md"), "new\n");
        assert_eq!(device.text("note.md"), "one\ntwo\n");
        assert_eq!(device.text("other.md"), "text 5\n");
        assert_eq!(device.text("deleted.md"), "old\n");
    }
    assert_eq!(devices[0].remote_tree(), devices[0].tree());
    let log = devices[0].engine().activities(100).unwrap();
    let kinds: Vec<_> = log.iter().map(|activity| activity.kind).collect();
    let count = |kind| kinds.iter().filter(|known| **known == kind).count();
    assert_eq!(count(ActivityKind::ServerWentBack), 1);
}

/// The version of the last common text has the same number on the restored server as another text.
#[test]
fn a_note_that_changed_on_both_sides_of_a_restored_server_keeps_both_changes() {
    for knows_old_text in [true, false] {
        let world = World::new();
        let mut devices = pair(&world);
        devices[0].write("note.md", "# Title\n\none\n");
        devices[0].write("same.md", "# Title\n\none\n");
        world.settle(&mut devices);
        let backup = world.server.fork(world.clock.clone());
        for path in ["note.md", "same.md"] {
            devices[0].write(path, "# Title\n\none\nnewer\n");
        }
        world.settle(&mut devices[..1]);
        if !knows_old_text {
            fs::remove_dir_all(devices[0].root().join(".pitaya/history")).unwrap();
        }
        devices[0].close();

        world.server.go_back_to(&backup);
        let mut third = world.device(2);
        world.settle(slice::from_mut(&mut third));
        third.write("note.md", "# Title changed\n\none\n");
        world.settle(slice::from_mut(&mut third));
        devices[0].reopen();
        world.settle(&mut devices[..1]);
        world.settle(slice::from_mut(&mut third));
        let text = devices[0].text("note.md");
        if knows_old_text {
            assert_eq!(text, "# Title changed\n\none\nnewer\n");
            assert_eq!(third.text("note.md"), text);
        } else {
            assert!(
                text.contains("# Title changed\n") && text.contains("newer\n"),
                "{text}"
            );
            assert_eq!(devices[0].engine().status().conflicts, 1);
        }
        assert_eq!(devices[0].text("same.md"), "# Title\n\none\nnewer\n");
        assert_eq!(third.text("same.md"), "# Title\n\none\nnewer\n");
    }
}

fn went_back(device: &mut Device) -> bool {
    let log = device.engine().activities(100).unwrap();
    let went_back = |activity: &Activity| activity.kind == ActivityKind::ServerWentBack;
    log.iter().any(went_back)
}

#[test]
fn a_server_that_cleans_up_its_events_did_not_go_back() {
    for is_told in [true, false] {
        let world = World::new();
        let mut devices = pair(&world);
        devices[0].write("note.md", "one\n");
        devices[0].write("gone.md", "gone\n");
        world.settle(&mut devices);
        devices[0].close();
        devices[1].delete("gone.md");
        world.settle(&mut devices[1..]);
        if is_told {
            for _ in 0..8 {
                world.server.drop_old_events(&vault_id());
            }
        } else {
            world.server.lose_events(&vault_id());
            devices[1].write("note.md", "two\n");
            world.settle(&mut devices[1..]);
        }
        world.wait(25 * 60 * 60);
        devices[0].reopen();
        world.settle(&mut devices);
        assert!(!devices[0].tree().contains_key("gone.md"));
        assert!(!devices[0].remote_tree().contains_key("gone.md"));
        assert!(!devices.iter_mut().any(went_back));
    }
}

/// The server hides the last event, which is none that it lacks.
#[test]
fn a_server_that_restricts_the_last_note_did_not_go_back() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("note.md", "one\n");
    world.settle(&mut devices);
    devices[0].write("secret.md", "secret\n");
    world.settle(&mut devices);
    let rules = [("secret.md", AccessLevel::None)];
    let access = limited(AccessLevel::Edit, &rules);
    world.server.set_access(&vault_id(), MEMBER, access);
    for device in &mut devices {
        device.engine().server_changed();
    }
    world.wait(60);
    world.settle(&mut devices);
    assert!(!devices.iter_mut().any(went_back));
}

/// As after a clock that was years ahead is set right.
#[test]
fn a_clock_that_goes_back_does_not_stop_sync() {
    for is_open in [true, false] {
        let world = World::new();
        let mut devices = pair(&world);
        world.clock.advance(YEAR);
        devices[0].write("note.md", "one\n");
        world.settle(&mut devices);
        if !is_open {
            devices[0].close();
        }
        world.clock.go_back(YEAR);
        if !is_open {
            devices[0].reopen();
        }
        devices[0].tick();
        world.wait(1);
        devices[1].restart();
        devices[1].write("note.md", "two\n");
        devices[1].write("new.md", "new\n");
        world.settle(&mut devices[1..]);
        for _ in 0..3 {
            world.wait(31);
            while devices[0].tick().is_zero() {}
        }
        assert_eq!(devices[0].text("note.md"), "two\n");
        assert_eq!(devices[0].text("new.md"), "new\n");
    }
}

#[test]
fn a_wrong_key_uploads_nothing() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].write("note.md", "one");
    world.settle(&mut devices);

    let other = world.device(1);
    other.write("mine.md", "text");
    let key = VaultKey::generate().unwrap();
    let mut engine = Engine::open(EngineOptions {
        vault: other.vault().clone(),
        files: VaultFiles::new(other.client.clone(), vault_id(), key),
        preferences: SyncPreferences::default(),
        notes: Box::new(NoOpenNotes),
        uploads_at_once: 4,
    })
    .unwrap();
    engine.tick();
    assert!(matches!(
        engine.status().phase,
        Phase::Interrupted {
            problem: Problem::WrongKey,
            ..
        }
    ));
    assert_eq!(devices[0].remote_tree().len(), 1);
}

fn refusal(status: u16, code: &str, seconds: &str) -> Response {
    Response {
        status,
        headers: vec![("Retry-After".to_owned(), seconds.to_owned())],
        body: Box::new(Cursor::new(format!(r#"{{"code": "{code}"}}"#))),
    }
}

fn engine_over(world: &World, device: &Device, transport: Arc<dyn Transport>) -> Engine {
    let secrets = Arc::new(MemorySecrets::default());
    secrets.set(SERVER, &session(device.number)).unwrap();
    let client = client(device.number, transport, secrets, world.clock.clone());
    Engine::open(EngineOptions {
        vault: device.vault().clone(),
        files: VaultFiles::new(client, vault_id(), device.key.clone()),
        preferences: SyncPreferences::default(),
        notes: Box::new(NoOpenNotes),
        uploads_at_once: 8,
    })
    .unwrap()
}

/// Refuses everything with the same code.
struct Refusing(&'static str);

impl Transport for Refusing {
    fn send(&self, _: Request) -> Result<Response, TransportError> {
        Ok(refusal(503, self.0, "5"))
    }
}

#[test]
fn a_busy_server_is_no_problem_but_a_broken_one_is() {
    let world = World::new();
    let phase = |device: &Device, code| {
        let mut engine = engine_over(&world, device, Arc::new(Refusing(code)));
        assert!(engine.tick() > Duration::ZERO);
        engine.status().phase
    };
    assert_eq!(phase(&world.device(0), "server_busy"), Phase::Syncing);
    assert!(matches!(
        phase(&world.device(1), ""),
        Phase::Interrupted {
            problem: Problem::Server(_),
            ..
        }
    ));
}

/// Takes two uploads at a time, and finds the first one too early.
struct Narrow {
    server: TestServer,
    uploads: AtomicUsize,
    active: AtomicUsize,
}

impl Transport for Narrow {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        const AT_ONCE: usize = 2;
        if request.method != Method::Post || !request.url.ends_with("/files") {
            return self.server.send(request);
        }
        if self.uploads.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(refusal(429, "rate_limited", "1"));
        }
        let answer = if self.active.fetch_add(1, Ordering::SeqCst) < AT_ONCE {
            thread::sleep(Duration::from_millis(20));
            self.server.send(request)
        } else {
            Ok(refusal(503, "server_busy", "5"))
        };
        self.active.fetch_sub(1, Ordering::SeqCst);
        answer
    }
}

#[test]
fn a_server_that_takes_fewer_uploads_at_once_does_not_stop_the_others() {
    const NOTES: usize = 24;
    let world = World::new();
    let device = world.device(0);
    for number in 0..NOTES {
        device.write(&format!("{number}.md"), "text");
    }
    let narrow = Arc::new(Narrow {
        server: world.server.clone(),
        uploads: AtomicUsize::new(0),
        active: AtomicUsize::new(0),
    });
    let mut engine = engine_over(&world, &device, narrow.clone());
    for _ in 0..10 {
        engine.tick();
    }
    assert_eq!(engine.status().phase, Phase::UpToDate);
    assert_eq!(device.remote_tree().len(), NOTES);
    let refused = narrow.uploads.load(Ordering::SeqCst) - NOTES;
    assert!(refused <= 8, "{refused} uploads were refused");
}

/// Takes only uploads that fit into the space that the vault has left.
struct Full {
    server: TestServer,
    space: AtomicUsize,
    refused: AtomicUsize,
}

impl Full {
    fn new(server: TestServer) -> Arc<Self> {
        Arc::new(Self {
            server,
            space: AtomicUsize::new(0),
            refused: AtomicUsize::new(0),
        })
    }
}

impl Transport for Full {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.method == Method::Post && request.url.ends_with("/files") {
            let size = request.body.as_ref().map_or(0, |body| body.len());
            if size > self.space.load(Ordering::SeqCst) {
                self.refused.fetch_add(1, Ordering::SeqCst);
                return Ok(refusal(507, "quota_exceeded", "0"));
            }
        }
        self.server.send(request)
    }
}

#[test]
fn a_full_vault_still_gets_what_others_change() {
    const NOTES: usize = 3000;
    let world = World::new();
    let mut devices = pair(&world);
    let device = world.device(2);
    for number in 0..NOTES {
        device.write(&format!("{number}.md"), &"text ".repeat(100 + number % 7));
    }
    let full = Full::new(world.server.clone());
    let mut engine = engine_over(&world, &device, full.clone());
    engine.tick();
    devices[0].write("from another.md", "text");
    world.settle(&mut devices);
    for _ in 0..NOTES / 50 + 10 {
        engine.tick();
    }
    assert_eq!(device.text("from another.md"), "text");
    let status = engine.status();
    assert_eq!(status.phase, Phase::UpToDate);
    assert_eq!(status.waiting.len(), NOTES);
    assert!(status.is_full);
    let log = engine.activities(100).unwrap();
    let told = log.iter().filter(|line| line.kind == ActivityKind::Waiting);
    assert_eq!(told.count(), 1);
    let refused = full.refused.swap(0, Ordering::SeqCst);
    assert!(refused < 40, "{refused} uploads were refused at first");

    for _ in 0..3600 / 5 {
        world.wait(5);
        engine.tick();
    }
    let refused = full.refused.swap(0, Ordering::SeqCst);
    assert!(refused < 200, "{refused} uploads were refused in an hour");

    full.space.store(usize::MAX, Ordering::SeqCst);
    engine.sync_now();
    for _ in 0..NOTES / 50 + 10 {
        engine.tick();
    }
    assert_eq!(engine.status().phase, Phase::UpToDate);
    assert!(!engine.status().is_full);
    assert_eq!(devices[0].remote_tree().len(), NOTES + 1);
}

/// Takes three uploads, and then none for an hour. The seconds differ between refusals.
struct Metered {
    server: TestServer,
    uploads: AtomicUsize,
}

impl Transport for Metered {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.method == Method::Post
            && request.url.ends_with("/files")
            && let upload @ 3..=5 = self.uploads.fetch_add(1, Ordering::SeqCst)
        {
            let seconds = (3595 + upload).to_string();
            return Ok(refusal(429, "upload_budget_exceeded", &seconds));
        }
        self.server.send(request)
    }
}

#[test]
fn changes_arrive_while_the_server_takes_no_uploads() {
    let world = World::new();
    let mut devices = pair(&world);
    let device = world.device(2);
    for number in 0..60 {
        device.write(&format!("{number}.md"), "text");
    }
    let metered = Arc::new(Metered {
        server: world.server.clone(),
        uploads: AtomicUsize::new(0),
    });
    let mut engine = engine_over(&world, &device, metered.clone());
    engine.tick();
    devices[0].write("from another.md", "text");
    world.settle(&mut devices);
    for _ in 0..10 {
        world.wait(60);
        engine.tick();
    }
    assert_eq!(device.text("from another.md"), "text");
    assert!(matches!(
        engine.status().phase,
        Phase::Interrupted {
            problem: Problem::Busy,
            ..
        }
    ));
    drop(engine);
    let mut engine = engine_over(&world, &device, metered.clone());
    for _ in 0..5 {
        engine.tick();
    }
    assert!(matches!(
        engine.status().phase,
        Phase::Interrupted {
            problem: Problem::Busy,
            ..
        }
    ));
    assert!(metered.uploads.load(Ordering::SeqCst) <= 3 + 8);

    world.wait(3600);
    for _ in 0..10 {
        engine.tick();
    }
    assert_eq!(engine.status().phase, Phase::UpToDate);
    assert_eq!(devices[0].remote_tree().len(), 61);
}

/// Counts the questions about files.
struct Asked {
    server: TestServer,
    questions: AtomicUsize,
}

impl Transport for Asked {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.url.contains("/files/info") || request.url.contains("/files/list") {
            self.questions.fetch_add(1, Ordering::SeqCst);
        }
        self.server.send(request)
    }
}

#[test]
fn a_first_upload_goes_on_after_a_restart_without_asking_for_each_file() {
    const NOTES: usize = 300;
    let world = World::new();
    let device = world.device(0);
    for number in 0..NOTES {
        device.write(&format!("{number}.md"), "text");
    }
    let asked = Arc::new(Asked {
        server: world.server.clone(),
        questions: AtomicUsize::new(0),
    });
    let mut engine = engine_over(&world, &device, asked.clone());
    engine.tick();
    drop(engine);
    assert!(device.remote_tree().len() < NOTES);

    let mut engine = engine_over(&world, &device, asked.clone());
    asked.questions.store(0, Ordering::SeqCst);
    for _ in 0..20 {
        engine.tick();
    }
    assert_eq!(engine.status().phase, Phase::UpToDate);
    let questions = asked.questions.load(Ordering::SeqCst);
    assert!(questions < 10, "{questions} questions");
}

/// Another person makes a file after this device learned that the server does not have it.
struct Overtaken {
    server: TestServer,
    other: Mutex<Option<VaultFiles>>,
}

impl Transport for Overtaken {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.method == Method::Post
            && request.url.ends_with("/files")
            && let Some(other) = self.other.lock().unwrap().take()
        {
            let path = "299.md".parse().unwrap();
            other.upload(&path, b"from another", Some(0)).unwrap();
        }
        self.server.send(request)
    }
}

#[test]
fn a_file_that_another_person_makes_during_the_first_upload_is_kept() {
    let world = World::new();
    let device = world.device(0);
    for number in 0..300 {
        device.write(&format!("{number}.md"), "text");
    }
    let mut engine = engine_over(&world, &device, Arc::new(world.server.clone()));
    engine.tick();
    drop(engine);
    assert!(!device.remote_tree().contains_key("299.md"));

    let overtaken = Arc::new(Overtaken {
        server: world.server.clone(),
        other: Mutex::new(Some(world.device(1).files())),
    });
    let mut engine = engine_over(&world, &device, overtaken.clone());
    for _ in 0..20 {
        engine.tick();
    }
    assert!(overtaken.other.lock().unwrap().is_none());
    let text = device.text("299.md");
    assert!(
        text.contains("text") && text.contains("from another"),
        "{text}"
    );
    assert!(world.device(2).remote_tree()["299.md"].contains("from another"));
}

/// A person renames a note while its new version is on the way.
struct RenamedMeanwhile {
    server: TestServer,
    vault: Mutex<Option<Vault>>,
}

impl Transport for RenamedMeanwhile {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.url.contains("/files?")
            && let Some(vault) = self.vault.lock().unwrap().take()
        {
            vault.rename(&place("Pay.md"), &place("Plan.md")).unwrap();
        }
        self.server.send(request)
    }
}

#[test]
fn a_note_that_is_renamed_during_a_download_does_not_come_back_under_its_old_name() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("Pay.md", LETTER);
    world.settle(&mut devices);
    let text = format!("{LETTER}and more\n");
    devices[0].write("Pay.md", &text);
    world.settle(&mut devices[..1]);

    let renamed = Arc::new(RenamedMeanwhile {
        server: world.server.clone(),
        vault: Mutex::new(Some(devices[1].vault().clone())),
    });
    let device = &mut devices[1];
    device.engine = None;
    device.engine = Some(engine_over(&world, device, renamed.clone()));
    world.wait(31);
    world.settle(&mut devices);

    assert!(renamed.vault.lock().unwrap().is_none());
    for device in &devices {
        assert_eq!(device.tree(), [("Plan.md".to_owned(), text.clone())].into());
    }
}

/// The vault reports each file that arrives as changed, and the file is looked at again.
#[test]
fn the_progress_counts_a_file_once() {
    const NOTES: usize = 120;
    let world = World::new();
    let mut devices = pair(&world);
    for number in 0..NOTES {
        devices[0].write(&format!("{number}.md"), "text");
    }
    world.settle(&mut devices[..1]);
    let mut before = 0;
    for _ in 0..40 {
        devices[1].tick();
        let status = devices[1].engine().status();
        if status.phase == Phase::Syncing {
            assert_eq!(status.done + status.pending, NOTES);
            assert!(status.done >= before);
            before = status.done;
        }
        world.wait(1);
    }
    assert!(before > 0);
    assert_eq!(devices[1].engine().status().phase, Phase::UpToDate);
}

#[test]
fn the_state_of_the_old_engine_helps_to_merge_but_deletes_nothing() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\ntwo\nthree\n");
    devices[0].write("kept.md", "kept");
    world.settle(&mut devices);
    let ancestor = sync::ContentHash::of(b"one\ntwo\nthree\n").to_string();
    let kept = sync::ContentHash::of(b"kept").to_string();
    devices[0].write("note.md", "ONE\ntwo\nthree\n");
    world.settle(&mut devices[..1]);

    let old = world.device(2);
    let state = Connection::open(old.root().join(".pitaya/sync.db")).unwrap();
    state
        .execute_batch(&format!(
            "CREATE TABLE fileState (filePath TEXT PRIMARY KEY, localHash TEXT, remoteHash TEXT,
                ancestorHash TEXT, localMtime INTEGER, localSize INTEGER,
                syncStatus TEXT NOT NULL, serverVersion INTEGER);
             CREATE TABLE memberKeyPins (userId TEXT PRIMARY KEY, fingerprint TEXT NOT NULL,
                pendingFingerprint TEXT);
             INSERT INTO memberKeyPins VALUES ('bob', 'print', NULL);
             INSERT INTO fileState VALUES
                ('note.md', '{ancestor}', '{ancestor}', '{ancestor}', 1, 1, 'synced', 1),
                ('kept.md', '{kept}', '{kept}', '{kept}', 1, 1, 'synced', 1);
             PRAGMA user_version = 4;"
        ))
        .unwrap();
    drop(state);
    old.write("note.md", "one\ntwo\nTHREE\n");
    let mut devices = [old];
    world.settle(&mut devices);

    assert_eq!(devices[0].text("note.md"), "ONE\ntwo\nTHREE\n");
    assert_eq!(devices[0].text("kept.md"), "kept");
    devices[0].close();
    let state = Connection::open(devices[0].root().join(".pitaya/sync.db")).unwrap();
    let pins: String = state
        .query_row("SELECT fingerprint FROM memberKeyPins", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(pins, "print");
}

#[test]
fn settings_sync_only_where_the_person_chose_so() {
    let world = World::new();
    let mut devices = pair(&world);
    let bookmarks = SyncPreferences {
        sync_bookmarks: true,
        ..SyncPreferences::default()
    };
    devices[0].preferences = bookmarks.clone();
    let write = |device: &Device, name: &str, text: &str| {
        let location = device.root().join(".pitaya").join(name);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
    };
    write(&devices[0], "bookmarks.json", r#"{"a": 1}"#);
    write(&devices[0], "app.json", r#"{"theme": "dark"}"#);
    write(&devices[0], "comments/note.md.json", "{}");
    world.settle(&mut devices);
    let remote = devices[0].remote_tree();
    let synced: Vec<_> = remote.keys().map(String::as_str).collect();
    assert_eq!(
        synced,
        [".pitaya/bookmarks.json", ".pitaya/comments/note.md.json"]
    );
    assert!(
        devices[1]
            .root()
            .join(".pitaya/comments/note.md.json")
            .exists()
    );
    assert!(!devices[1].root().join(".pitaya/bookmarks.json").exists());
    let comments = place(".pitaya/comments/note.md.json");
    assert_eq!(devices[1].heard, [comments]);

    write(&devices[1], "bookmarks.json", r#"{"b": 2}"#);
    devices[1].engine().set_preferences(bookmarks).unwrap();
    world.settle(&mut devices);
    for device in &devices {
        let text = device.text(".pitaya/bookmarks.json");
        let merged: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(merged, serde_json::json!({ "a": 1, "b": 2 }));
    }

    devices[1]
        .engine()
        .set_preferences(SyncPreferences::default())
        .unwrap();
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree().len(), 2);
    assert!(devices[1].root().join(".pitaya/bookmarks.json").exists());
}

#[test]
fn what_the_server_refuses_waits_and_the_rest_goes_on() {
    let world = World::new();
    world.server.set_rules(Rules {
        max_upload_bytes: 1000,
        ..Rules::default()
    });
    let mut devices = [world.device(0)];
    devices[0].write("big.md", &"long ".repeat(1000));
    devices[0].write("small.md", "small");
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree().len(), 1);
    let status = devices[0].engine().status();
    assert_eq!(status.waiting.len(), 1);
    assert_eq!(status.waiting[0].path, "big.md");

    world.server.set_plan(OWNER, false);
    devices[0].write("later.md", "later");
    for _ in 0..3 {
        world.wait(31);
        devices[0].tick();
    }
    let phase = devices[0].engine().status().phase;
    assert!(matches!(
        phase,
        Phase::Interrupted {
            problem: Problem::Plan(_),
            ..
        }
    ));
    world.server.set_plan(OWNER, true);
    devices[0].write("big.md", "short");
    devices[0].engine().sync_now();
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree().len(), 3);
    assert!(devices[0].engine().status().waiting.is_empty());
}

#[test]
fn a_file_whose_content_the_server_lost_waits_and_the_rest_goes_on() {
    for has_batch in [true, false] {
        let world = World::new();
        world.server.set_rules(Rules {
            has_batch,
            ..Rules::default()
        });
        let mut devices = [world.device(0), world.device(1)];
        for path in ["one.md", "lost.md", "two.md"] {
            devices[0].write(path, path);
        }
        world.settle(&mut devices[..1]);
        world.server.lose_content(&vault_id(), "lost.md");
        world.settle(&mut devices);
        assert_eq!(devices[1].tree().len(), 2);
        let status = devices[1].engine().status();
        assert_eq!(status.phase, Phase::UpToDate);
        assert_eq!(status.waiting.len(), 1);
        assert_eq!(status.waiting[0].path, "lost.md");
        assert!(status.waiting[0].reason.contains("lost its content"));
        world.wait(7 * 60 * 60);
        world.settle(&mut devices);
        assert_eq!(devices[0].tree().len(), 3);

        devices[0].write("lost.md", "written again");
        world.settle(&mut devices);
        assert_eq!(devices[1].text("lost.md"), "written again");
        assert!(devices[1].engine().status().waiting.is_empty());
    }
}

#[test]
fn names_that_differ_only_in_case_do_not_overwrite_each_other() {
    let world = World::new();
    let mut devices = [world.device(0)];
    let files = devices[0].files();
    files
        .upload(&"Note.md".parse().unwrap(), b"upper", None)
        .unwrap();
    files
        .upload(&"note.md".parse().unwrap(), b"lower", None)
        .unwrap();
    let can_hold_both = {
        fs::write(devices[0].root().join("probe"), "").unwrap();
        let is_same = devices[0].root().join("PROBE").exists();
        fs::remove_file(devices[0].root().join("probe")).unwrap();
        !is_same
    };
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree().len(), 2);
    let expected = if can_hold_both { 0 } else { 1 };
    assert_eq!(devices[0].engine().status().waiting.len(), expected);
    world.wait(25 * 60 * 60);
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree().len(), 2);
}

#[test]
fn both_versions_of_an_attachment_stay_even_with_a_long_name() {
    let world = World::new();
    let mut devices = pair(&world);
    let name = format!("{}.png", "é".repeat(120));
    devices[0].write(&name, "from one");
    devices[1].write(&name, "from two");
    world.settle(&mut devices);
    let tree = devices[0].tree();
    assert_eq!(tree, devices[1].tree());
    let versions: BTreeSet<_> = tree.values().map(String::as_str).collect();
    assert_eq!(versions, BTreeSet::from(["from one", "from two"]));
}

/// The server counts the versions of a new file from the start when its path was free, so a version
/// that this device knows can belong to another file.
#[test]
fn a_new_file_at_a_known_path_is_not_taken_for_the_old_one() {
    let world = World::new();
    world.server.set_rules(Rules {
        rename_leaves_tombstone: false,
        ..Rules::default()
    });
    let mut devices = pair(&world);
    devices[0].write("note.md", "first\n");
    world.settle(&mut devices);
    world.wait(31);
    devices[0].tick();
    devices[1].rename("note.md", "moved.md");
    devices[1].write("note.md", "second\n");
    for _ in 0..4 {
        world.wait(2);
        devices[1].tick();
    }
    assert_eq!(devices[1].remote_tree()["note.md"], "second\n");

    devices[0].write("note.md", "first\nand more\n");
    devices[0].tick();
    world.wait(4);
    devices[0].tick();
    world.settle(&mut devices);
    let all: String = devices[0].tree().into_values().collect();
    for text in ["first", "second", "and more"] {
        assert!(all.contains(text), "{text:?} is missing in {all}");
    }
}

/// The other device moves the first copy over the original. The copy that is still here then says
/// nothing about where its content will be.
#[test]
fn a_version_is_not_left_to_a_copy_that_another_device_moves_away() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("picture.png", "one");
    devices[1].write("picture.png", "two");
    world.settle(&mut devices);
    let tree = devices[0].tree();
    let (copy, version) = tree
        .iter()
        .find(|(path, _)| *path != "picture.png")
        .unwrap();

    devices[0].delete("picture.png");
    devices[0].rename(copy, "picture.png");
    for _ in 0..4 {
        world.wait(4);
        devices[0].tick();
    }
    devices[1].write("picture.png", "three");
    world.settle(&mut devices);
    let tree = devices[0].tree();
    assert_eq!(tree, devices[1].tree());
    let versions: BTreeSet<_> = tree.values().map(String::as_str).collect();
    assert_eq!(versions, BTreeSet::from([version.as_str(), "three"]));
}

/// News from the server about a file that waits for a person has no effect yet, so the engine must
/// ask again when the wait ends, however it ends.
#[test]
fn a_decision_by_hand_does_not_hide_what_the_server_did_meanwhile() {
    let world = World::new();
    let mut devices = pair(&world);
    for name in ["deleted.md", "changed.md"] {
        devices[0].write(name, "start\nmiddle\nend\n");
    }
    world.settle(&mut devices);
    for name in ["deleted.md", "changed.md"] {
        devices[0].write(name, "start\nfrom one\nend\n");
    }
    world.settle(&mut devices[..1]);
    for name in ["deleted.md", "changed.md"] {
        devices[1].write(name, "start\nfrom two\nend\n");
    }
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts().len(), 2);

    devices[0].delete("deleted.md");
    devices[0].write("changed.md", "start\nfrom one\nend\nmore\n");
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts().len(), 2);

    for name in ["deleted.md", "changed.md"] {
        devices[1].write(name, "start\nfrom one\nend\n");
    }
    for _ in 0..4 {
        world.wait(4);
        devices[1].tick();
    }
    let changed = "start\nfrom one\nend\nmore\n".to_owned();
    let expected = BTreeMap::from([("changed.md".to_owned(), changed)]);
    assert_eq!(devices[0].remote_tree(), expected);
    assert_eq!(devices[1].tree(), expected);
}

#[test]
fn a_new_member_gets_the_key_and_one_whose_key_changed_waits_for_a_person() {
    let world = World::new();
    let mut owner = [world.device(0)];
    owner[0].write("note.md", "text");
    world.settle(&mut owner);
    let password = Password::new(PASSWORD.to_owned());
    let member = world.stranger();
    let account = member
        .register("eve@example.org", &password, "Eve")
        .unwrap();
    let (invite, _) = world
        .server
        .invite(&vault_id(), "eve@example.org", "editor", "");
    member.accept_invite(&invite).unwrap();
    owner[0].engine().people_changed();
    world.settle(&mut owner);
    assert!(matches!(
        member.vault_key(&vault_id()).unwrap(),
        VaultKeyAccess::Open(key) if key == owner[0].key
    ));

    let other = *IdentityKey::generate().unwrap().public_key();
    world
        .server
        .replace_public_key("eve@example.org", &other.to_string());
    owner[0].engine().people_changed();
    world.settle(&mut owner);
    let status = owner[0].engine().status();
    let [changed] = &status.changed_keys[..] else {
        panic!("the other key was not noticed");
    };
    assert_eq!(changed.member, account.account.user_id);
    assert_eq!(changed.offered, other.fingerprint().to_string());
    let pending = owner[0].client.pending_vault_keys(&vault_id()).unwrap();
    assert_eq!(pending.items.len(), 1);

    let changed = changed.clone();
    owner[0]
        .engine()
        .trust_key(&changed.member, &changed.offered)
        .unwrap();
    world.settle(&mut owner);
    assert_eq!(owner[0].engine().status().changed_keys, []);
    let pending = owner[0].client.pending_vault_keys(&vault_id()).unwrap();
    assert!(pending.items.is_empty());
}

#[test]
fn the_old_name_of_a_renamed_note_is_not_among_the_deleted() {
    let world = World::new();
    let mut devices = [world.device(0)];
    devices[0].write("old.md", "one");
    devices[0].write("gone.md", "lost");
    world.settle(&mut devices);
    devices[0].rename("old.md", "new.md");
    devices[0].delete("gone.md");
    world.settle(&mut devices);
    devices[0].write("new.md", "two");
    world.settle(&mut devices);
    let history = ServerHistory::new(devices[0].files());
    let deleted: Vec<_> = history
        .deleted()
        .unwrap()
        .into_iter()
        .map(|(path, _)| path.to_string())
        .collect();
    assert_eq!(deleted, ["gone.md"]);
}

#[test]
fn a_cleanup_takes_old_versions_and_deleted_notes_and_no_text_of_a_device() {
    let world = World::new();
    let mut devices = pair(&world);
    for name in ["a.md", "b.md", "gone.md"] {
        devices[0].write(name, "one\n");
    }
    world.settle(&mut devices);
    for name in ["a.md", "b.md"] {
        devices[0].write(name, "two\n");
    }
    devices[0].delete("gone.md");
    world.settle(&mut devices);
    devices[1].close();
    devices[0].write("a.md", "three\n");
    world.settle(&mut devices[..1]);

    let history = ServerHistory::new(devices[0].files());
    let usage = history.usage().unwrap().unwrap();
    assert_eq!(
        (usage.old_versions.count, usage.deleted_files.count),
        (3, 1)
    );
    assert_eq!(history.clean_up(&usage).unwrap(), usage.bytes);
    assert_eq!(history.usage().unwrap().unwrap().bytes, 0);
    assert_eq!(history.versions(&place("a.md")).unwrap().len(), 1);
    assert!(history.deleted().unwrap().is_empty());

    fs::write(devices[1].root().join("a.md"), "mine\n").unwrap();
    devices[1].reopen();
    world.settle(&mut devices);
    assert_eq!(devices[1].text("b.md"), "two\n");
    assert!(!devices[1].tree().contains_key("gone.md"));
    assert_eq!(devices[1].engine().conflicts(), [place("a.md")]);
    let text = devices[1].text("a.md");
    assert!(text.contains("mine") && text.contains("three"), "{text}");
}

/// Moves a note while the app is closed.
fn move_unseen(device: &mut Device, from: &str, to: &str, text: &str) {
    device.close();
    let root = device.root().to_owned();
    fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
    fs::rename(root.join(from), root.join(to)).unwrap();
    fs::write(root.join(to), text).unwrap();
    device.reopen();
}

fn has_history(device: &Device, path: &str) -> bool {
    let history = ServerHistory::new(device.files());
    history
        .versions(&place(path))
        .is_ok_and(|versions| !versions.is_empty())
}

const LETTER: &str = "# Salaries\n\nAda gets ten.\nBob gets nine.\n";

#[test]
fn a_note_that_moves_into_a_closed_folder_takes_its_versions_along() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("Closed/first.md", "first");
    devices[0].write("Pay.md", LETTER);
    world.settle(&mut devices);
    let client = devices[0].client.clone();
    client
        .change_path_rule(&vault_id(), "Closed/", |rule| rule.restricted = true)
        .unwrap();
    world.wait(11 * 60);
    world.settle(&mut devices);

    let text = LETTER.replace("ten", "twelve");
    move_unseen(&mut devices[0], "Pay.md", "Closed/Pay.md", &text);
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree()["Closed/Pay.md"], text);
    assert!(!has_history(&devices[1], "Pay.md"));
    assert!(!devices[1].tree().contains_key("Closed/Pay.md"));
    let history = ServerHistory::new(devices[0].files());
    assert!(history.versions(&place("Closed/Pay.md")).unwrap().len() > 1);

    let waiting = devices[1].engine().status().waiting;
    assert!(waiting.iter().all(|file| file.path == "Closed/first.md"));
    let log = format!("{:?}", devices[1].engine().activities(100).unwrap());
    assert!(!log.contains("Closed/Pay.md"), "{log}");

    let text = text.replace("nine", "eight");
    move_unseen(&mut devices[0], "Closed/Pay.md", "Pay.md", &text);
    world.settle(&mut devices);
    assert_eq!(devices[1].text("Pay.md"), text);
    let history = ServerHistory::new(devices[1].files());
    assert_eq!(history.versions(&place("Pay.md")).unwrap().len(), 1);
}

#[test]
fn a_note_that_moves_out_of_sync_leaves_no_versions_behind() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].preferences.excluded_paths = vec!["Private".to_owned()];
    for name in ["Seen.md", "Same.md", "Edited.md", "Deleted.md"] {
        devices[0].write(name, &format!("{LETTER}{name}\n"));
    }
    devices[0].write("Private/other.md", "other");
    let comments = ".pitaya/comments/Same.md.json";
    devices[0].write(comments, "{}");
    world.settle(&mut devices);
    assert!(has_history(&devices[1], comments));
    devices[0].rename("Seen.md", "Private/Seen.md");
    world.settle(&mut devices);
    move_unseen(
        &mut devices[0],
        "Same.md",
        "Private/Same.md",
        &format!("{LETTER}Same.md\n"),
    );
    world.settle(&mut devices);
    move_unseen(
        &mut devices[0],
        "Edited.md",
        "Private/Edited.md",
        &format!("{LETTER}changed\n"),
    );
    world.settle(&mut devices);
    devices[0].delete("Deleted.md");
    world.settle(&mut devices);
    assert!(!has_history(&devices[1], comments));
    for name in ["Seen.md", "Same.md", "Edited.md"] {
        assert!(!has_history(&devices[1], name), "{name}");
        assert!(devices[0].tree().contains_key(&format!("Private/{name}")));
    }
    assert!(devices[1].tree().is_empty());
    let history = ServerHistory::new(devices[1].files());
    let deleted = history.deleted().unwrap();
    let deleted: Vec<_> = deleted.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(deleted, ["Deleted.md"]);
    assert!(history.erase(&place("Deleted.md")).unwrap());
    assert!(!has_history(&devices[1], "Deleted.md"));
    assert!(history.deleted().unwrap().is_empty());
}

/// A vault with a folder that only the owner reads, and an open one. Every note has two versions.
fn with_closed_folder(world: &World, devices: &mut [Device], notes: &[&str]) {
    for text in ["first", "second"] {
        for note in notes {
            devices[0].write(note, &format!("{LETTER}{note} {text}\n"));
        }
        devices[0].write("Open/there.md", text);
        world.settle(devices);
    }
    let closed = |rule: &mut PathRule| rule.restricted = true;
    let client = devices[0].client.clone();
    client
        .change_path_rule(&vault_id(), "Closed/", closed)
        .unwrap();
    world.wait(11 * 60);
    world.settle(devices);
}

fn versions(device: &Device, path: &str) -> usize {
    let history = ServerHistory::new(device.files());
    history
        .versions(&place(path))
        .map_or(0, |found| found.len())
}

#[test]
fn a_note_that_leaves_a_closed_folder_leaves_its_versions_there() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    let comments = |note: &str| format!(".pitaya/comments/{note}.json");
    let quoted = comments("Closed/Seen.md");
    let notes = [
        "Closed/Seen.md",
        "Closed/Unseen.md",
        "Closed/Sub/deep.md",
        "Closed/stays.md",
        &quoted,
    ];
    with_closed_folder(&world, &mut devices, &notes);
    devices[0].rename("Closed/Seen.md", "Open/Seen.md");
    let text = devices[0].text(&quoted);
    devices[0].delete(&quoted);
    devices[0].write(&comments("Open/Seen.md"), &text);
    devices[0].rename("Closed/Sub", "Open/Sub");
    world.settle(&mut devices);
    let text = devices[0].text("Closed/Unseen.md");
    move_unseen(&mut devices[0], "Closed/Unseen.md", "Unseen.md", &text);
    world.settle(&mut devices);
    let moved = [
        ("Closed/Seen.md", "Open/Seen.md"),
        ("Closed/Unseen.md", "Unseen.md"),
        ("Closed/Sub/deep.md", "Open/Sub/deep.md"),
        (&quoted, &comments("Open/Seen.md")),
    ];
    for (from, to) in moved {
        assert_eq!(devices[1].text(to), devices[0].text(to), "{to}");
        assert_eq!(versions(&devices[1], to), 1, "{to}");
        assert_eq!(versions(&devices[1], from), 0, "{from}");
        assert_eq!(versions(&devices[0], from), 2, "{from}");
        assert!(!devices[0].tree().contains_key(from), "{from}");
    }

    devices[0].rename("Closed", "Moved");
    world.settle(&mut devices);
    assert_eq!(versions(&devices[0], "Moved/stays.md"), 3);
    assert!(!devices[1].tree().contains_key("Moved/stays.md"));
}

/// Moves a note out of the closed folder on a device that stops after some steps. Returns whether
/// the server was then between the new file and the deletion.
fn stops_between(world: &World, devices: &mut [Device], steps: i64) -> bool {
    devices[0].rename("Closed/Pay.md", "Open/Pay.md");
    devices[0].fuse.light(steps);
    for _ in 0..6 {
        devices[0].tick();
        let there = devices[1].remote_tree();
        if there.contains_key("Closed/Pay.md") && there.contains_key("Open/Pay.md") {
            return true;
        }
        world.wait(1);
    }
    false
}

/// How many notes a device still means to delete on the server.
fn waiting_deletions(device: &Device) -> usize {
    let database = Connection::open(device.root().join(".pitaya/sync.db")).unwrap();
    let count = "SELECT count(*) FROM fact WHERE name LIKE 'deleted %'";
    database.query_row(count, [], |row| row.get(0)).unwrap()
}

#[test]
fn another_note_in_the_place_that_a_note_left_halfway_stays() {
    let mut has_stopped = false;
    for steps in 1..40 {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        with_closed_folder(&world, &mut devices, &["Closed/Pay.md"]);
        let text = devices[0].text("Closed/Pay.md");
        if !stops_between(&world, &mut devices, steps) {
            continue;
        }
        has_stopped = true;
        devices[0].write("Closed/Pay.md", "something else\n");
        world.settle(&mut devices);
        let tree = devices[1].remote_tree();
        assert_eq!(tree["Closed/Pay.md"], "something else\n", "{steps}");
        assert_eq!(tree["Open/Pay.md"], text, "{steps}");
        assert_eq!(waiting_deletions(&devices[0]), 0, "{steps}");
    }
    assert!(has_stopped);
}

#[test]
fn a_note_that_came_back_from_halfway_can_move_again() {
    let mut has_stopped = false;
    for steps in 1..40 {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        let notes = ["Closed/Pay.md", "Closed/Sub/one.md"];
        with_closed_folder(&world, &mut devices, &notes);
        let text = devices[0].text("Closed/Pay.md");
        if !stops_between(&world, &mut devices, steps) {
            continue;
        }
        has_stopped = true;
        move_unseen(&mut devices[0], "Open/Pay.md", "Closed/Pay.md", &text);
        world.settle(&mut devices);
        assert_eq!(waiting_deletions(&devices[0]), 0, "{steps}");
        let before = versions(&devices[0], "Closed/Pay.md");
        move_unseen(&mut devices[0], "Closed/Pay.md", "Closed/Sub/Pay.md", &text);
        world.settle(&mut devices);
        assert_eq!(versions(&devices[0], "Closed/Sub/Pay.md"), before + 1);
    }
    assert!(has_stopped);
}

#[test]
fn a_note_that_came_back_to_a_closed_folder_can_move_again() {
    for is_sent in [false, true] {
        for is_seen in [false, true] {
            let world = World::new();
            let mut devices = [world.device(0), world.device(3)];
            with_closed_folder(
                &world,
                &mut devices,
                &["Closed/Pay.md", "Closed/Sub/one.md"],
            );
            let text = devices[0].text("Closed/Pay.md");
            let id = devices[0].client.device_id().unwrap();
            devices[0].rename("Closed/Pay.md", "Open/Pay.md");
            devices[0].tick();
            if is_sent {
                world.settle(&mut devices);
            } else {
                world.server.set_offline(id.as_str(), true);
                devices[0].tick();
            }
            if is_seen {
                devices[0].rename("Open/Pay.md", "Closed/Pay.md");
                devices[0].tick();
            } else {
                move_unseen(&mut devices[0], "Open/Pay.md", "Closed/Pay.md", &text);
            }
            world.server.set_offline(id.as_str(), false);
            world.wait(11 * 60);
            world.settle(&mut devices);
            assert_eq!(devices[0].remote_tree()["Closed/Pay.md"], text);
            assert!(!devices[0].remote_tree().contains_key("Open/Pay.md"));
            assert_eq!(waiting_deletions(&devices[0]), 0);

            let before = versions(&devices[0], "Closed/Pay.md");
            move_unseen(&mut devices[0], "Closed/Pay.md", "Closed/Sub/Pay.md", &text);
            world.settle(&mut devices);
            assert_eq!(versions(&devices[0], "Closed/Sub/Pay.md"), before + 1);
        }
    }
}

#[test]
fn a_note_keeps_its_versions_where_the_same_people_read_it() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    with_closed_folder(&world, &mut devices, &["Closed/Pay.md"]);
    let client = devices[0].client.clone();
    let overview = client.overview(&vault_id()).unwrap();
    let mut members = overview.members.items.into_iter();
    let member = members.find(|member| member.email == MEMBER).unwrap();
    let member = Principal::User(member.user_id);
    client
        .change_path_rule(&vault_id(), "Closed/", |rule| {
            rule.set(&member, Some(AccessLevel::View));
        })
        .unwrap();
    world.settle(&mut devices);
    devices[0].rename("Closed/Pay.md", "Open/Pay.md");
    world.settle(&mut devices);
    assert_eq!(versions(&devices[1], "Open/Pay.md"), 3);
}

#[test]
fn what_is_closed_itself_stays_closed_when_an_editor_moves_it() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    with_closed_folder(
        &world,
        &mut devices,
        &["Closed/Pay.md", "Closed/Sub/deep.md", "Closed/stays.md"],
    );
    let client = devices[0].client.clone();
    let overview = client.overview(&vault_id()).unwrap();
    let mut members = overview.members.items.into_iter();
    let member = members.find(|member| member.email == MEMBER).unwrap();
    let member = Principal::User(member.user_id);
    for path in ["Closed/", "Closed/Pay.md", "Closed/Sub/"] {
        client
            .change_path_rule(&vault_id(), path, |rule| {
                rule.restricted = true;
                rule.set(&member, Some(AccessLevel::Edit));
            })
            .unwrap();
    }
    world.wait(11 * 60);
    world.settle(&mut devices);
    devices[1].rename("Closed/Pay.md", "Open/Pay.md");
    devices[1].rename("Closed/Sub", "Open/Sub");
    world.settle(&mut devices);
    let rules = client.overview(&vault_id()).unwrap().rules.items;
    for (file, rule) in [
        ("Open/Pay.md", "Open/Pay.md"),
        ("Open/Sub/deep.md", "Open/Sub/"),
    ] {
        assert!(devices[0].tree().contains_key(file), "{file}");
        let mut rules = rules.iter();
        assert!(
            rules.any(|known| known.path == rule && known.restricted),
            "{rule}"
        );
    }
}

#[test]
fn a_note_that_leaves_a_closed_folder_is_never_lost_nor_doubled() {
    let mut has_stopped_between = false;
    for steps in 1..40 {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1), world.device(3)];
        with_closed_folder(&world, &mut devices, &["Closed/Pay.md"]);
        let text = devices[0].text("Closed/Pay.md");
        let is_edited = steps % 2 == 0;
        has_stopped_between |= stops_between(&world, &mut devices, steps);
        let edited = text.replace("nine", "eight");
        if is_edited {
            devices[1].write("Closed/Pay.md", &edited);
        }
        world.settle(&mut devices);
        let tree = devices[0].tree();
        assert_eq!(tree, devices[1].tree());
        assert_eq!(tree["Open/Pay.md"], text);
        assert_eq!(tree.get("Closed/Pay.md"), is_edited.then_some(&edited));
        assert_eq!(devices[2].text("Open/Pay.md"), text);
        assert_eq!(versions(&devices[2], "Open/Pay.md"), 1);
    }
    assert!(has_stopped_between);
}

#[test]
fn a_device_that_stops_while_it_erases_holds_no_other_up() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("Pay.md", LETTER);
    world.settle(&mut devices);
    let files = devices[0].files();
    let path = "Pay.md".parse().unwrap();
    files.delete(&path, None).unwrap();
    let trace = b"The versions of this file were removed.\n";
    files.upload(&path, trace, None).unwrap();
    world.settle(&mut devices[1..]);
    assert!(devices[1].tree().is_empty());
}

#[test]
fn a_deleted_note_with_a_copy_out_of_sync_keeps_its_versions() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].preferences.excluded_paths = vec!["Private".to_owned()];
    let names = [
        "Old.md",
        "New.md",
        "Once.md",
        "Unseen.md",
        "Off.md",
        "Both.md",
        "Late.md",
    ];
    let text = |name: &str| format!("{LETTER}{name}\n");
    for name in names {
        devices[0].write(name, &text(name));
    }
    devices[0].write("Private/Old.md", &text("Old.md"));
    devices[0].write("Private/Unseen.md", &format!("{LETTER}changed\n"));
    world.settle(&mut devices);

    devices[0].delete("Old.md");
    devices[0].write("Private/copy.md", &text("New.md"));
    devices[0].delete("New.md");
    world.settle(&mut devices);

    let root = devices[0].root().to_owned();
    let copy = |name: &str| {
        fs::copy(root.join(name), root.join("Private").join(name)).unwrap();
    };
    let look = |device: &Device| {
        device.vault().refresh(&place("Private")).unwrap();
        device.vault().refresh(&VaultPath::root()).unwrap();
    };
    copy("Once.md");
    look(&devices[0]);
    world.settle(&mut devices);
    fs::remove_file(root.join("Once.md")).unwrap();
    look(&devices[0]);
    world.settle(&mut devices);

    devices[0].close();
    fs::remove_file(root.join("Unseen.md")).unwrap();
    copy("Late.md");
    devices[0].reopen();
    devices[0].write("Private/Off.md", &text("Off.md"));
    devices[0].delete("Off.md");
    world.settle(&mut devices);
    fs::remove_file(root.join("Late.md")).unwrap();
    look(&devices[0]);
    world.settle(&mut devices);

    devices[0].preferences.excluded_paths.push("Both.md".into());
    devices[0].restart();
    world.settle(&mut devices);

    let history = ServerHistory::new(devices[0].files());
    let deleted = history.deleted().unwrap();
    let mut deleted: Vec<_> = deleted.iter().map(|(path, _)| path.as_str()).collect();
    deleted.sort_unstable();
    let mut gone: Vec<_> = names
        .into_iter()
        .filter(|name| *name != "Both.md")
        .collect();
    gone.sort_unstable();
    assert_eq!(deleted, gone);
}

#[test]
fn a_note_in_a_folder_without_access_waits_visibly() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    let rules = limited(AccessLevel::Edit, &[("closed/", AccessLevel::None)]);
    world.server.set_access(&vault_id(), MEMBER, rules);
    devices[1].write("closed/new.md", "mine");
    world.settle(&mut devices);
    let waiting = devices[1].engine().status().waiting;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].path, "closed/new.md");
}

/// Another file with the same old text takes the path and brings its versions along. They say
/// nothing about whether the upload arrived.
#[test]
fn a_lost_upload_is_not_found_in_the_versions_of_another_file() {
    for steps in 1..40 {
        let world = World::new();
        let mut devices = pair(&world);
        devices[0].write("old.md", "one\nkept\n");
        world.settle(&mut devices);
        devices[0].write("old.md", "one\n");
        world.settle(&mut devices);

        devices[1].write("note.md", "one\nkept\n");
        devices[1].fuse.light(steps);
        devices[1].tick();
        devices[1].fuse.light(0);
        devices[0].rename("old.md", "note.md");
        devices[0].tick();
        world.settle(&mut devices);

        let tree = devices[0].tree();
        assert_eq!(tree, devices[1].tree());
        let has_line = tree.values().any(|text| text.contains("kept"));
        assert!(has_line, "after {steps} steps: {tree:?}");
    }
}

/// The device had the same text at this path before. That old version says nothing about whether
/// the new upload arrived.
#[test]
fn a_lost_upload_is_not_found_in_an_older_version_of_the_same_device() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("picture.png", "mine");
    world.settle(&mut devices);
    devices[0].delete("picture.png");
    world.settle(&mut devices);

    devices[0].write("picture.png", "mine");
    devices[1].write("picture.png", "theirs");
    devices[1].tick();
    world.wait(20);
    devices[1].tick();
    world.settle(&mut devices);

    let tree = devices[0].tree();
    assert_eq!(tree, devices[1].tree());
    let has_text = |text: &str| tree.values().any(|other| other == text);
    assert!(has_text("theirs"), "{tree:?}");
    assert!(has_text("mine"), "{tree:?}");
}

#[test]
fn a_copy_of_a_note_that_was_just_renamed_and_changed_keeps_the_versions() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].preferences.excluded_paths = vec!["Private".to_owned()];
    devices[0].write("Pay.md", LETTER);
    devices[0].write("Plan.md", "a plan\n");
    world.settle(&mut devices);

    devices[0].delete("Plan.md");
    devices[0].rename("Pay.md", "Plan.md");
    let text = format!("{LETTER}and more\n");
    devices[0].write("Plan.md", &text);
    devices[0].write("Private/Pay.md", &text);
    devices[0].tick();
    devices[0].write("Plan.md", &format!("{text}and even more\n"));
    world.settle(&mut devices);

    let history = ServerHistory::new(devices[0].files());
    let deleted = history.deleted().unwrap();
    assert!(deleted.iter().any(|(path, _)| path.as_str() == "Pay.md"));
}

/// Leaves on the server what a device leaves there that stops while it erases a file.
fn leave_trace(device: &Device, path: &str) {
    let files = device.files();
    let path = path.parse().unwrap();
    if files.info(&path).unwrap().is_some() {
        files.delete(&path, None).unwrap();
    }
    let trace = b"The versions of this file were removed.\n";
    files.upload(&path, trace, None).unwrap();
}

#[test]
fn a_rename_takes_no_trace_of_an_erased_file_along() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("Pay.md", LETTER);
    world.settle(&mut devices);
    leave_trace(&devices[0], "Pay.md");
    devices[1].rename("Pay.md", "Moved.md");
    world.settle(&mut devices);
    assert!(devices[0].remote_tree().is_empty());
    assert!(devices[1].tree().is_empty());
}

#[test]
fn the_trace_of_an_erased_file_is_no_note_among_many_changes() {
    let world = World::new();
    let mut devices = pair(&world);
    world.settle(&mut devices);
    leave_trace(&devices[0], "Pay.md");
    let files = devices[0].files();
    for number in 0..30 {
        let path = format!("{number}.md").parse().unwrap();
        files.upload(&path, LETTER.as_bytes(), None).unwrap();
    }
    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].tree().len(), 30);
    let log = devices[1].engine().activities(500).unwrap();
    assert!(
        !log.iter()
            .any(|entry| { entry.path == "Pay.md" && entry.kind == ActivityKind::Downloaded })
    );
}

/// Another device deleted the note, and made its own under the new name.
#[test]
fn a_rename_does_not_take_the_note_of_another_device_for_its_own() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("old.md", "mine\n");
    world.settle(&mut devices);
    devices[0].rename("old.md", "new.md");
    let files = devices[1].files();
    files.delete(&"old.md".parse().unwrap(), None).unwrap();
    let path = "new.md".parse().unwrap();
    files.upload(&path, b"another\n", None).unwrap();
    for _ in 0..4 {
        world.wait(4);
        devices[0].tick();
    }
    let text = devices[0].text("new.md");
    assert!(
        text.contains("mine") && text.contains("another"),
        "{text:?}"
    );
}

/// The new file says nothing about the old one, which another device renamed meanwhile.
#[test]
fn a_file_that_took_the_place_of_a_note_is_no_change_of_it() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("Pay.md", LETTER);
    world.settle(&mut devices);
    devices[1].rename("Pay.md", "Moved.md");
    world.settle(&mut devices[1..]);
    devices[0].write("Pay.md", "Another page\n");
    world.settle(&mut devices);
    let tree = devices[0].tree();
    assert_eq!(tree, devices[1].tree());
    assert_eq!(tree["Moved.md"], LETTER);
    assert_eq!(tree["Pay.md"], "Another page\n");
}

#[test]
fn a_vault_that_another_device_still_uploads_is_not_listed_for_every_step() {
    let world = World::new();
    let mut devices = pair(&world);
    world.settle(&mut devices);
    for number in 0..600 {
        devices[0].write(&format!("{number}.md"), "text");
    }
    devices[0].tick();
    world.wait(20);
    for _ in 0..4 {
        devices[0].tick();
    }
    world.server.forget_requests();
    for _ in 0..12 {
        devices[0].tick();
        devices[1].engine().server_changed();
        devices[1].tick();
    }
    let requests = world.server.requests();
    let lists = requests.iter().filter(|request| {
        request.target.contains("/files/list") && !request.target.contains("cursor")
    });
    assert!(lists.count() < 5);
    world.settle(&mut devices);
    assert_eq!(devices[1].tree().len(), 600);
}

/// What the second device has after it was away: the note that it wrote in got another name, and
/// another note has the old one. `on_return` runs once it can reach the server again.
fn return_to_a_taken_name(
    world: &World,
    was: &str,
    is: &str,
    on_return: impl FnOnce(&mut Device),
) -> [Device; 2] {
    let mut devices = pair(world);
    devices[0].write("plan.md", was);
    world.settle(&mut devices);
    let away = devices[1].client.device_id().unwrap();
    world.server.set_offline(away.as_str(), true);
    devices[1].write("plan.md", is);
    devices[1].tick();
    devices[0].rename("plan.md", "old plan.md");
    world.settle(&mut devices[..1]);
    for text in ["Something\n", "Something else\n\nentirely\n"] {
        devices[0].write("plan.md", text);
        world.settle(&mut devices[..1]);
    }
    world.server.set_offline(away.as_str(), false);
    on_return(&mut devices[1]);
    world.settle(&mut devices);
    devices
}

fn assert_apart(devices: &[Device; 2], is: &str) {
    let expected = BTreeMap::from([
        ("old plan.md".to_owned(), is.to_owned()),
        (
            "plan.md".to_owned(),
            "Something else\n\nentirely\n".to_owned(),
        ),
    ]);
    for device in devices {
        assert_eq!(device.tree(), expected, "device {}", device.number);
    }
}

const PLAN: &str = "Plan\n\nBuy milk\n\nCall Ana\n";
const LONGER_PLAN: &str = "Plan\n\nBuy milk\n\nCall Ana and Bia\n";

#[test]
fn a_renamed_note_and_another_with_its_name_stay_apart_after_a_crash_at_any_step() {
    for steps in 1..40 {
        let world = World::new();
        let devices = return_to_a_taken_name(&world, PLAN, LONGER_PLAN, |device| {
            device.fuse.light(steps);
            device.tick();
            device.tick();
            device.fuse.light(0);
        });
        assert_apart(&devices, LONGER_PLAN);
    }
}

#[test]
fn a_renamed_note_and_another_with_its_name_stay_apart_on_a_bad_connection() {
    for seed in 0..40 {
        let world = World::new();
        let devices = return_to_a_taken_name(&world, PLAN, LONGER_PLAN, |device| {
            world.server.set_faults(Faults {
                refuse: 100,
                busy: 100,
                lose: 50,
                cut: 50,
                seed,
                ..Faults::default()
            });
            for _ in 0..12 {
                device.tick();
                world.wait(5);
            }
            world.server.set_faults(Faults::default());
        });
        assert_apart(&devices, LONGER_PLAN);
    }
}

#[test]
fn a_renamed_note_and_another_with_its_name_stay_apart_without_the_list_of_changes() {
    let world = World::new();
    let devices = return_to_a_taken_name(&world, PLAN, LONGER_PLAN, |_| {
        for _ in 0..3 {
            world.server.drop_old_events(&vault_id());
        }
    });
    assert_apart(&devices, LONGER_PLAN);
}

#[test]
fn a_file_that_was_renamed_and_deleted_elsewhere_makes_room_for_another() {
    for path in ["plan.md", "scan.pdf"] {
        for is_changed in [false, true] {
            let world = World::new();
            let mut devices = pair(&world);
            devices[0].write(path, PLAN);
            world.settle(&mut devices);
            let away = devices[1].client.device_id().unwrap();
            world.server.set_offline(away.as_str(), true);
            if is_changed {
                devices[1].write(path, LONGER_PLAN);
            }
            devices[0].rename(path, "old");
            world.settle(&mut devices[..1]);
            devices[0].delete("old");
            world.settle(&mut devices[..1]);
            devices[0].write(path, "another\n");
            world.settle(&mut devices[..1]);
            world.server.set_offline(away.as_str(), false);
            world.settle(&mut devices);
            let mut expected = BTreeMap::from([(path.to_owned(), "another\n".to_owned())]);
            if is_changed {
                expected.insert("old".to_owned(), LONGER_PLAN.to_owned());
            }
            for device in &devices {
                assert_eq!(device.tree(), expected, "{path} {is_changed}");
            }
        }
    }
}

#[test]
fn a_file_that_was_deleted_without_an_answer_takes_no_other_one_along() {
    let mut lost = 0;
    for seed in 0..30 {
        let world = World::new();
        let mut devices = pair(&world);
        devices[0].write("plan.md", "first\n");
        devices[1].write("other.md", "second\n");
        world.settle(&mut devices);
        let away = devices[0].client.device_id().unwrap();
        let is_there = || {
            let files = world.server.files(&vault_id());
            files.iter().any(|(path, _)| path.contains("plan"))
        };
        fs::remove_file(devices[0].root().join("plan.md")).unwrap();
        devices[0].vault().rescan().unwrap();
        world.server.set_faults(Faults {
            lose: 300,
            seed,
            ..Faults::default()
        });
        while is_there() {
            devices[0].tick();
            world.wait(1);
        }
        world.server.set_faults(Faults::default());
        world.server.set_offline(away.as_str(), true);
        let status = devices[0].engine().status();
        lost += usize::from(status.pending > 0);
        world.settle(&mut devices[1..]);
        devices[1].rename("other.md", "plan.md");
        world.settle(&mut devices[1..]);
        devices[0].write("back.md", "first\n");
        world.server.set_offline(away.as_str(), false);
        world.settle(&mut devices);
        for device in &devices {
            assert_eq!(device.text("plan.md"), "second\n");
            assert_eq!(device.text("back.md"), "first\n");
        }
    }
    assert!(lost > 0);
}

#[test]
fn a_deletion_that_the_server_refuses_leaves_nothing_behind() {
    let is_marked = |device: &Device| {
        let database = Connection::open(device.root().join(".pitaya/sync.db")).unwrap();
        let count = "SELECT count(*) FROM fact WHERE name LIKE 'deleted %'";
        database
            .query_row(count, [], |row| row.get::<_, i64>(0))
            .unwrap()
            > 0
    };
    let world = World::new();
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("plan.md", "first\n");
    world.settle(&mut devices);
    let client = &devices[0].client;
    let members = client.overview(&vault_id()).unwrap().members.items;
    let member = members.into_iter().find(|member| member.email == MEMBER);
    let reads = RuleEntry {
        principal: Principal::User(member.unwrap().user_id),
        level: AccessLevel::View,
    };
    client
        .change_path_rule(&vault_id(), "plan.md", |rule| {
            rule.restricted = true;
            rule.entries = vec![reads];
        })
        .unwrap();
    fs::remove_file(devices[1].root().join("plan.md")).unwrap();
    devices[1].vault().rescan().unwrap();
    for _ in 0..10 {
        devices[1].tick();
        world.wait(1);
    }
    assert!(!is_marked(&devices[1]));
    world.wait(25 * 60 * 60);
    devices[1].restart();
    world.settle(&mut devices);
    assert_eq!(devices[0].remote_tree()["plan.md"], "first\n");
    for device in &devices {
        assert_eq!(device.text("plan.md"), "first\n");
    }
}

#[test]
fn a_file_that_goes_back_to_an_old_text_is_sent_although_the_vault_missed_the_new_one() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("plan.md", "first\n");
    world.settle(&mut devices);
    let path = devices[1].root().join("plan.md");
    devices[1].write("plan.md", "second\n");
    fs::write(&path, "third text\n").unwrap();
    world.settle(&mut devices);
    assert_eq!(devices[0].text("plan.md"), "third text\n");
    fs::write(&path, "second\n").unwrap();
    devices[1].vault().rescan().unwrap();
    world.settle(&mut devices);
    assert_eq!(devices[0].text("plan.md"), "second\n");
}

#[test]
fn a_file_that_leaves_and_comes_back_is_sent_although_the_vault_missed_both() {
    let world = World::new();
    let mut devices = pair(&world);
    let path = devices[1].root().join("plan.md");
    let aside = devices[1].root().with_extension("aside");
    devices[1].write("plan.md", "first\n");
    fs::rename(&path, &aside).unwrap();
    world.settle(&mut devices);
    fs::rename(&aside, &path).unwrap();
    devices[1].vault().rescan().unwrap();
    world.settle(&mut devices);
    assert_eq!(devices[0].text("plan.md"), "first\n");
}

#[test]
fn a_copy_that_gets_the_name_of_a_deleted_file_is_not_taken_for_it() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("scan.pdf", "first\n");
    world.settle(&mut devices);
    let away = devices[1].client.device_id().unwrap();
    world.server.set_offline(away.as_str(), true);
    devices[1].write("copy.pdf", "first\n");
    devices[1].tick();
    devices[1].delete("scan.pdf");
    devices[1].tick();
    devices[1].rename("copy.pdf", "scan.pdf");
    devices[1].tick();
    devices[0].delete("scan.pdf");
    world.settle(&mut devices[..1]);
    world.server.set_offline(away.as_str(), false);
    world.settle(&mut devices);
    for device in &devices {
        assert_eq!(device.text("scan.pdf"), "first\n");
    }
}

/// A proxy whose server goes away before it answers the first question about a file.
struct Restarting {
    server: TestServer,
    is_restarting: AtomicBool,
    is_gone: AtomicBool,
}

impl Transport for Restarting {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if self.is_restarting.load(Ordering::SeqCst) && request.url.contains("/files/info") {
            self.is_gone.store(true, Ordering::SeqCst);
        }
        if !self.is_gone.load(Ordering::SeqCst) {
            return self.server.send(request);
        }
        Ok(Response {
            status: 404,
            headers: Vec::new(),
            body: Box::new(Cursor::new("404 page not found")),
        })
    }
}

#[test]
fn a_proxy_without_its_server_deletes_no_note() {
    let world = World::new();
    let mut devices = pair(&world);
    devices[0].write("note.md", "one\n");
    world.settle(&mut devices);
    let proxy = Arc::new(Restarting {
        server: world.server.clone(),
        is_restarting: AtomicBool::new(false),
        is_gone: AtomicBool::new(false),
    });
    let mut engine = engine_over(&world, &devices[0], proxy.clone());
    let go_on = |engine: &mut Engine| {
        for _ in 0..90 {
            engine.tick();
            world.wait(1);
        }
    };
    go_on(&mut engine);

    devices[1].write("note.md", "two\n");
    world.settle(&mut devices[1..]);
    proxy.is_restarting.store(true, Ordering::SeqCst);
    engine.people_changed();
    engine.server_changed();
    go_on(&mut engine);
    assert!(proxy.is_gone.load(Ordering::SeqCst));
    assert_eq!(devices[0].text("note.md"), "one\n");
    assert!(matches!(
        engine.status().phase,
        Phase::Interrupted {
            problem: Problem::Server(_),
            ..
        }
    ));

    proxy.is_restarting.store(false, Ordering::SeqCst);
    proxy.is_gone.store(false, Ordering::SeqCst);
    engine.sync_now();
    go_on(&mut engine);
    assert_eq!(devices[0].text("note.md"), "two\n");
}
