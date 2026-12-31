//! What stays of a note on the computer of someone who may no longer read it, and that no text of
//! it comes back to a place that is open to others.

use std::{
    collections::BTreeMap,
    env, fs,
    sync::{Arc, Mutex},
};

use pretty_assertions::assert_eq;
use sync::{Access, AccessLevel, AccessRule, PathRule};
use sync_engine::{ActivityKind, OpenNotes};
use sync_test_server::{Faults, Rules};
use vault::{Revision, TrashedContent, TrashedItem, VaultPath};

use crate::{
    simulation::Dice,
    world::{Device, MEMBER, World, place, vault_id},
};

const SECRET: &str = "secret\n";
/// How many seeds the random test runs.
const SEEDS: &str = "SYNC_LOST_SEEDS";
/// Another device renames a note, then again right after this one repeated the first rename.
const RENAMED_AGAIN: u64 = 34;
/// The access comes back and the note gets another name before the restored copy is compared.
const RENAMED_BEFORE_COMPARED: u64 = 4168;

fn restrict(device: &Device, path: &str) {
    device
        .client
        .change_path_rule(&vault_id(), path, |rule: &mut PathRule| {
            rule.restricted = true;
        })
        .unwrap();
}

fn reopen(device: &Device, path: &str) {
    device
        .client
        .change_path_rule(&vault_id(), path, |rule| rule.restricted = false)
        .unwrap();
}

/// The owner and an editor with the same notes.
fn shared(world: &World) -> [Device; 2] {
    let mut devices = [world.device(0), world.device(3)];
    devices[0].write("closed/pay.md", SECRET);
    devices[0].write("open.md", "open\n");
    world.settle(&mut devices);
    devices
}

/// A computer that stops while it renews its session has to sign in again, which is no concern here.
fn keep_sessions(world: &World) {
    world.server.set_rules(Rules {
        refresh_rotates: false,
        ..Rules::default()
    });
}

fn learn_access(world: &World, devices: &mut [Device]) {
    world.wait(11 * 60);
    world.settle(devices);
}

fn read_trashed(device: &Device, item: &TrashedItem) -> String {
    match device.vault().read_trashed(&item.id).unwrap() {
        TrashedContent::File(bytes) => String::from_utf8(bytes).unwrap(),
        TrashedContent::Folder(files) => panic!("a folder with {files:?}"),
    }
}

fn trashed(device: &Device) -> Vec<String> {
    let items = device.vault().trash().unwrap();
    items
        .iter()
        .map(|item| read_trashed(device, item))
        .collect()
}

/// Takes back what is nowhere else in the vault. Who has the note again and restores the old copy too
/// makes a second one on purpose.
fn restore_all(device: &Device) {
    for item in device.vault().trash().unwrap() {
        let text = read_trashed(device, &item);
        if !device.tree().values().any(|there| *there == text) {
            device.vault().restore(&item.id).unwrap();
        }
    }
}

fn holding(tree: &BTreeMap<String, String>) -> Vec<&str> {
    let found = tree.iter().filter(|(_, text)| text.contains("secret"));
    found.map(|(path, _)| path.as_str()).collect()
}

#[test]
fn a_lost_note_goes_to_the_trash_and_never_comes_back() {
    for (rule, moves, edits) in [
        ("closed/pay.md", true, false),
        ("closed/pay.md", true, true),
        ("closed/pay.md", false, false),
        ("closed/pay.md", false, true),
        ("closed/", true, true),
        ("closed/", false, false),
    ] {
        let world = World::new();
        let mut devices = shared(&world);
        restrict(&devices[0], rule);
        let text = if edits { "secret\nmine\n" } else { SECRET };
        devices[1].write("closed/pay.md", text);
        devices[1].tick();
        learn_access(&world, &mut devices);
        assert_eq!(trashed(&devices[1]), [text]);
        assert_eq!(devices[1].starts(), 0);
        assert!(holding(&devices[1].tree()).is_empty());
        assert_eq!(devices[0].remote_tree()["closed/pay.md"], SECRET);
        let log = devices[1].engine().activities(10).unwrap();
        let lost = log.iter().find(|entry| entry.kind == ActivityKind::Lost);
        assert_eq!(lost.unwrap().detail.is_empty(), !edits);

        if !edits {
            restore_all(&devices[1]);
        }
        world.settle(&mut devices);
        if moves {
            devices[0].rename("closed/pay.md", "elsewhere.md");
        } else {
            devices[0].delete("closed/pay.md");
        }
        learn_access(&world, &mut devices);
        devices[1].write("closed/pay.md", "secret\nand more\n");
        if edits {
            restore_all(&devices[1]);
        }
        devices[1].restart();
        world.wait(25 * 60 * 60);
        world.settle(&mut devices);
        let expected: &[&str] = if moves { &["elsewhere.md"] } else { &[] };
        assert_eq!(holding(&devices[0].remote_tree()), expected);
        assert_eq!(holding(&devices[0].tree()), expected);
        assert_eq!(devices[1].text("closed/pay.md"), "secret\nand more\n");
    }
}

#[test]
fn a_note_comes_back_with_the_access() {
    let world = World::new();
    let mut devices = shared(&world);
    restrict(&devices[0], "closed/");
    learn_access(&world, &mut devices);
    assert!(!devices[1].tree().contains_key("closed/pay.md"));
    devices[0].write("closed/pay.md", "secret\nnewer\n");
    world.settle(&mut devices);
    reopen(&devices[0], "closed/");
    learn_access(&world, &mut devices);
    assert_eq!(devices[1].text("closed/pay.md"), "secret\nnewer\n");
    devices[1].write("closed/pay.md", "secret\nnewer\nmine\n");
    world.settle(&mut devices);
    assert_eq!(devices[0].text("closed/pay.md"), "secret\nnewer\nmine\n");
}

/// A member who took the lost copy back out of the trash, where it waits, and may open the note
/// again.
fn waiting_copy(world: &World) -> [Device; 2] {
    let mut devices = shared(world);
    restrict(&devices[0], "closed/pay.md");
    learn_access(world, &mut devices);
    restore_all(&devices[1]);
    learn_access(world, &mut devices);
    assert_eq!(devices[1].text("closed/pay.md"), SECRET);
    reopen(&devices[0], "closed/pay.md");
    devices
}

#[test]
fn a_restored_copy_is_the_note_again_with_the_access() {
    for edits in [false, true] {
        let world = World::new();
        let mut devices = waiting_copy(&world);
        let text = if edits { "secret\nmine\n" } else { SECRET };
        devices[1].write("closed/pay.md", text);
        learn_access(&world, &mut devices);
        assert_eq!(devices[0].text("closed/pay.md"), text);
        devices[1].write("closed/pay.md", "secret\nmine\nmore\n");
        world.settle(&mut devices);
        assert_eq!(devices[0].text("closed/pay.md"), "secret\nmine\nmore\n");

        devices[0].rename("closed/pay.md", "closed/new.md");
        world.settle(&mut devices);
        assert_eq!(holding(&devices[0].remote_tree()), ["closed/new.md"]);
        assert_eq!(holding(&devices[1].tree()), ["closed/new.md"]);
    }
}

#[test]
fn a_restored_copy_waits_when_the_note_got_another_name() {
    for edits in [false, true] {
        let world = World::new();
        keep_sessions(&world);
        let mut devices = waiting_copy(&world);
        world.wait(120);
        for _ in 0..2 {
            devices[1].tick();
        }
        devices[0].rename("closed/pay.md", "closed/new.md");
        world.settle(&mut devices[..1]);
        learn_access(&world, &mut devices);
        if edits {
            devices[1].write("closed/pay.md", "secret\nmine\n");
            learn_access(&world, &mut devices);
        }
        assert_eq!(holding(&devices[0].remote_tree()), ["closed/new.md"]);
        assert_eq!(
            holding(&devices[1].tree()),
            ["closed/new.md", "closed/pay.md"]
        );

        // Another name is what the person is told to give it, and it ends the wait.
        devices[1].rename("closed/pay.md", "closed/mine.md");
        learn_access(&world, &mut devices);
        let both = ["closed/mine.md", "closed/new.md"];
        assert_eq!(holding(&devices[0].tree()), both);
        assert_eq!(holding(&devices[1].tree()), both);

        devices[1].delete("closed/mine.md");
        restrict(&devices[0], "closed/new.md");
        learn_access(&world, &mut devices);
        assert!(holding(&devices[1].remote_tree()).is_empty());
        assert_eq!(holding(&devices[0].remote_tree()), ["closed/new.md"]);
    }
}

#[test]
fn a_folder_that_someone_without_access_renames_stays_closed() {
    for (knows, is_open, restores) in [
        (false, true, false),
        (false, false, false),
        (true, true, true),
        (true, false, true),
    ] {
        let world = World::new();
        let mut devices = shared(&world);
        restrict(&devices[0], "closed/");
        if knows {
            learn_access(&world, &mut devices);
        }
        if restores {
            restore_all(&devices[1]);
            world.settle(&mut devices[1..]);
        }
        if is_open {
            devices[1].rename("closed", "mine");
        } else {
            devices[1].close();
            let root = devices[1].root().to_owned();
            fs::rename(root.join("closed"), root.join("mine")).unwrap();
            world.wait(25 * 60 * 60);
            devices[1].reopen();
        }
        learn_access(&world, &mut devices);
        devices[1].restart();
        world.wait(25 * 60 * 60);
        world.settle(&mut devices);
        let remote = devices[0].remote_tree();
        assert_eq!(
            holding(&remote),
            ["closed/pay.md"],
            "knows: {knows}, open: {is_open}"
        );
    }
}

struct Unsaved(Arc<Mutex<Vec<VaultPath>>>);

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
fn a_note_with_unsaved_text_goes_only_after_it_is_saved() {
    let world = World::new();
    let mut devices = shared(&world);
    let unsaved = Arc::new(Mutex::new(vec![place("closed/pay.md")]));
    let shown = Arc::clone(&unsaved);
    devices[1].notes = Arc::new(move || Box::new(Unsaved(Arc::clone(&shown))));
    devices[1].restart();
    restrict(&devices[0], "closed/pay.md");
    learn_access(&world, &mut devices);
    assert_eq!(devices[1].text("closed/pay.md"), SECRET);
    devices[0].rename("closed/pay.md", "elsewhere.md");
    world.settle(&mut devices);
    devices[1].write("closed/pay.md", "secret\ntyped\n");
    unsaved.lock().unwrap().clear();
    world.settle(&mut devices);
    assert_eq!(trashed(&devices[1]), ["secret\ntyped\n"]);
    assert_eq!(holding(&devices[0].remote_tree()), ["elsewhere.md"]);
}

#[test]
fn only_a_clear_answer_takes_notes_away() {
    let world = World::new();
    let mut devices = shared(&world);
    let everything = devices[1].tree();
    let viewer = Access::Limited {
        base: AccessLevel::View,
        rules: Vec::new(),
    };
    world.server.set_access(&vault_id(), MEMBER, viewer);
    learn_access(&world, &mut devices);
    assert_eq!(devices[1].tree(), everything);

    let device = devices[1].client.device_id().unwrap();
    restrict(&devices[0], "closed/");
    world.server.set_offline(device.as_str(), true);
    for _ in 0..30 {
        world.wait(60 * 60);
        devices[1].tick();
    }
    devices[1].restart();
    devices[1].tick();
    assert_eq!(devices[1].tree(), everything);

    world.server.set_offline(device.as_str(), false);
    world.server.revoke_sessions();
    for _ in 0..30 {
        world.wait(60 * 60);
        devices[1].tick();
    }
    assert_eq!(devices[1].tree(), everything);
    assert!(trashed(&devices[1]).is_empty());
}

/// The access that the server lists and what it does with a file can differ for a moment.
#[test]
fn a_file_that_the_server_still_hands_out_stays() {
    let world = World::new();
    let mut devices = shared(&world);
    let listed = Access::Limited {
        base: AccessLevel::Edit,
        rules: vec![AccessRule {
            path: "closed/".to_owned(),
            level: AccessLevel::None,
        }],
    };
    world.server.set_listed_access(&vault_id(), MEMBER, listed);
    learn_access(&world, &mut devices);
    assert_eq!(devices[1].text("closed/pay.md"), SECRET);
    assert!(trashed(&devices[1]).is_empty());
}

#[test]
fn a_crash_on_the_way_to_the_trash_deletes_nothing_elsewhere() {
    for steps in 1..60 {
        let world = World::new();
        keep_sessions(&world);
        let mut devices = shared(&world);
        restrict(&devices[0], "closed/pay.md");
        world.wait(11 * 60);
        devices[1].fuse.light(steps);
        for _ in 0..6 {
            devices[1].tick();
            world.wait(31);
        }
        if steps % 2 == 0 {
            devices[0].rename("closed/pay.md", "elsewhere.md");
        }
        devices[1].restart();
        world.settle(&mut devices);
        let there = if steps % 2 == 0 {
            "elsewhere.md"
        } else {
            "closed/pay.md"
        };
        assert_eq!(holding(&devices[0].remote_tree()), [there], "{steps}");
        assert_eq!(trashed(&devices[1]), [SECRET], "{steps}");
    }
}

/// Every note has a word of its own. Whatever happens, at most one file on the server has it.
fn lose_at_random(seed: u64) {
    let mut dice = Dice(seed);
    let world = World::new();
    keep_sessions(&world);
    let mut devices = [world.device(0), world.device(3)];
    let mut notes: BTreeMap<usize, String> = BTreeMap::new();
    for number in 0..6 {
        let path = format!("{}/{number}.md", dice.pick(&["one", "two"]));
        devices[0].write(&path, &format!("word{number}\n"));
        notes.insert(number, path);
    }
    world.settle(&mut devices);
    let faults = Faults {
        refuse: 40,
        busy: 20,
        lose: 40,
        cut: 20,
        repeat: 40,
        shuffle: 200,
        clean: if seed % 5 == 3 { 30 } else { 0 },
        seed,
    };
    world.server.set_faults(faults.clone());
    for round in 0..40 {
        let number = dice.below(6);
        let Some(path) = notes.get(&number).cloned() else {
            continue;
        };
        let is_there = devices[0].root().join(&path).exists();
        match dice.below(10) {
            0..3 if is_there => {
                let is_folder = dice.percent(30);
                let rule = match path.rsplit_once('/') {
                    Some((folder, _)) if is_folder => format!("{folder}/"),
                    _ => path,
                };
                world.server.set_faults(Faults::default());
                if dice.percent(70) {
                    restrict(&devices[0], &rule);
                } else {
                    reopen(&devices[0], &rule);
                }
                world.server.set_faults(faults.clone());
            }
            3..5 if is_there => {
                let to = format!("{}/{number} {round}.md", dice.pick(&["one", "two", "new"]));
                devices[0].rename(&path, &to);
                notes.insert(number, to);
            }
            5 if is_there => {
                devices[0].delete(&path);
                // Who still had the note then may bring it back from the trash.
                let word = format!("word{number}\n");
                if devices[1].tree().values().any(|text| text.contains(&word)) {
                    notes.remove(&number);
                } else {
                    notes.insert(number, "nowhere".to_owned());
                }
            }
            6 => restore_all(&devices[1]),
            7 => {
                let steps = i64::try_from(dice.below(40)).unwrap() + 1;
                devices[1].fuse.light(steps);
            }
            8 => devices[1].restart(),
            _ => {}
        }
        for _ in 0..dice.below(8) {
            let device = dice.below(2);
            devices[device].tick();
            world.wait([0, 2, 40, 700][dice.below(4)]);
        }
    }
    world.server.set_faults(Faults::default());
    devices[1].fuse.light(0);
    learn_access(&world, &mut devices);
    let remote = devices[0].remote_tree();
    // A rename whose answer got lost can leave two files too, but not from this computer.
    let log = devices[1].engine().activities(1000).unwrap();
    let paths = |kind| {
        let entries = log.iter().filter(move |entry| entry.kind == kind);
        entries.map(|entry| entry.path.as_str())
    };
    // A note that was moved, and closed only a moment later, can look like any deleted one.
    let deleted: Vec<_> = paths(ActivityKind::TrashedHere).collect();
    let sent: Vec<_> = paths(ActivityKind::Uploaded)
        .filter(|path| !deleted.contains(path))
        .collect();
    for (number, path) in &notes {
        let word = format!("word{number}\n");
        let found = remote
            .iter()
            .filter(|(other, text)| *other != path && text.contains(&word))
            .find(|(other, _)| sent.contains(&other.as_str()));
        assert_eq!(found, None, "note {number} of run {seed}");
    }
}

#[test]
fn lost_notes_never_come_back_at_random() {
    let seeds = env::var(SEEDS).map_or(20, |seeds| seeds.parse().unwrap());
    for seed in (0..seeds).chain([RENAMED_AGAIN, RENAMED_BEFORE_COMPARED]) {
        lose_at_random(seed);
    }
}
