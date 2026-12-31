//! A restricted note that two people change at the same time, one of them without a connection. A
//! third person, who may not read it, looks on.

use std::{collections::BTreeSet, fs};

use sync::AccessLevel::{self, Edit, View};
use sync_engine::{
    LiveRole,
    link::{self, Server},
};

use crate::{
    trades::learn_access,
    trades::{OPEN, RESTRICTED, relocate, secrets, with_restricted_note, world, write},
    world::{Device, World, vault_id},
};

type Changes<'a> = &'a dyn Fn(&World, &mut Device);

/// What the third person could read, and the person who was offline in the end.
fn meet(level: AccessLevel, offline: Changes, meanwhile: Changes) -> (BTreeSet<String>, Device) {
    let world = world();
    let (mut devices, reader) = with_restricted_note(&world);
    if level != Edit {
        for path in ["own.md", "closed/"] {
            let set = |rule: &mut sync::PathRule| rule.entries[0].level = level;
            let client = &devices[0].client;
            client.change_path_rule(&vault_id(), path, set).unwrap();
        }
        learn_access(&world, &mut devices[..1]);
    }
    let id = devices[1].client.device_id().unwrap();
    world.server.set_offline(id.as_str(), true);
    offline(&world, &mut devices[1]);
    devices[1].tick();
    meanwhile(&world, &mut devices[0]);
    world.settle(&mut devices[..1]);
    world.server.set_offline(id.as_str(), false);
    let mut seen = BTreeSet::new();
    for _ in 0..30 {
        for device in &mut devices {
            device.tick();
            seen.extend(secrets(&reader));
        }
        world.wait(5);
    }
    world.settle(&mut devices);
    seen.extend(secrets(&reader));
    let [_, device] = devices;
    (seen, device)
}

fn assert_apart(name: &str, level: AccessLevel, offline: Changes, meanwhile: Changes) {
    let (seen, device) = meet(level, offline, meanwhile);
    assert_eq!(seen, BTreeSet::new(), "{name}");
    let mut texts = device.tree().into_values();
    assert!(texts.any(|text| text.contains("changed")), "{name}");
}

fn rename_note(_: &World, device: &mut Device) {
    write(device, "own.md", CHANGED);
    relocate(device, "own.md", "mine.md");
}

fn rename_folder(_: &World, device: &mut Device) {
    write(device, "closed/note.md", CHANGED);
    relocate(device, "closed", "mine");
}

fn rename_in_folder(_: &World, device: &mut Device) {
    write(device, "closed/note.md", CHANGED);
    relocate(device, "closed/note.md", "closed/mine.md");
}

const CHANGED: &str = "public words\n\na secret changed\n";

#[test]
fn both_rename_a_restricted_note_or_one_deletes_it() {
    let rename_closed = |world: &World, device: &mut Device| {
        write(device, "own.md", CHANGED);
        device.close();
        let root = device.root().to_owned();
        fs::rename(root.join("own.md"), root.join("mine.md")).unwrap();
        device.reopen();
        world.wait(1);
    };
    let ways: [(&str, Changes); 2] = [("open app", &rename_note), ("closed app", &rename_closed)];
    for (way, offline) in ways {
        for is_deleted in [false, true] {
            for has_new_note in [false, true] {
                let meanwhile = |world: &World, device: &mut Device| {
                    match is_deleted {
                        true => device.delete("own.md"),
                        false => relocate(device, "own.md", "kept.md"),
                    }
                    world.settle(std::slice::from_mut(device));
                    if has_new_note {
                        write(device, "own.md", OPEN);
                    }
                };
                let name = format!("{way}, deleted: {is_deleted}, new note: {has_new_note}");
                assert_apart(&name, Edit, offline, &meanwhile);
            }
        }
    }
}

#[test]
fn both_rename_a_restricted_folder_or_a_note_in_it() {
    let cases: [(&str, Changes, Changes); 5] = [
        ("both the folder", &rename_folder, &|_, device| {
            relocate(device, "closed", "kept");
        }),
        (
            "a new note in the old folder",
            &rename_folder,
            &|world, device| {
                relocate(device, "closed", "kept");
                world.settle(std::slice::from_mut(device));
                write(device, "closed/note.md", OPEN);
            },
        ),
        ("one the note", &rename_folder, &|_, device| {
            relocate(device, "closed/note.md", "closed/kept.md");
        }),
        ("one the folder", &rename_in_folder, &|_, device| {
            relocate(device, "closed", "kept");
        }),
        ("one deletes the note", &rename_folder, &|_, device| {
            device.delete("closed/note.md");
        }),
    ];
    for (name, offline, meanwhile) in cases {
        assert_apart(name, Edit, offline, meanwhile);
    }
}

#[test]
fn a_restricted_note_whose_name_cannot_reach_the_other_side_waits() {
    let nothing = |_: &World, _: &mut Device| {};
    assert_apart("may only read", View, &rename_note, &nothing);
    assert_apart("may only read the folder", View, &rename_folder, &nothing);
    assert_apart("the name is taken", Edit, &rename_note, &|_, device| {
        write(device, "mine.md", OPEN);
    });

    // Stands for a name that this system does not allow, such as one with a colon on Windows.
    let long = format!("{}.md", "long".repeat(80));
    for has_new_note in [false, true] {
        let change = |_: &World, device: &mut Device| write(device, "own.md", CHANGED);
        let meanwhile = |world: &World, device: &mut Device| {
            let (from, to) = ("own.md".parse().unwrap(), long.parse().unwrap());
            device.files().rename(&from, &to, None).unwrap();
            fs::remove_file(device.root().join("own.md")).unwrap();
            device.vault().rescan().unwrap();
            world.settle(std::slice::from_mut(device));
            if has_new_note {
                write(device, "own.md", OPEN);
            }
        };
        assert_apart("a name that cannot be here", Edit, &change, &meanwhile);
    }
}

#[test]
fn a_restricted_note_that_was_lost_sends_nothing_after_a_rename() {
    let (seen, _) = meet(Edit, &rename_note, &|_, device| {
        let close = |rule: &mut sync::PathRule| rule.entries.clear();
        let client = &device.client;
        client
            .change_path_rule(&vault_id(), "own.md", close)
            .unwrap();
        relocate(device, "own.md", "kept.md");
    });
    assert_eq!(seen, BTreeSet::new());
}

/// Without the comments, which go along, and only with their newest text.
fn notes(seen: &BTreeSet<String>) -> BTreeSet<&str> {
    let versions = seen.iter().filter(|name| !name.starts_with(".pitaya/"));
    versions
        .map(|name| name.trim_end_matches(" None").trim_end_matches(" Some(1)"))
        .collect()
}

#[test]
fn a_person_can_open_a_restricted_text_on_purpose() {
    let nothing = |_: &World, _: &mut Device| {};
    let copy = |_: &World, device: &mut Device| write(device, "copy.md", RESTRICTED);
    let (seen, _) = meet(Edit, &copy, &nothing);
    assert_eq!(notes(&seen), BTreeSet::from(["copy.md"]));

    let take_out = |_: &World, device: &mut Device| {
        write(device, "closed/note.md", CHANGED);
        relocate(device, "closed/note.md", "open/out.md");
    };
    let rename: Changes = &|_, device| relocate(device, "closed/note.md", "closed/kept.md");
    for meanwhile in [&nothing as Changes, rename] {
        let (seen, _) = meet(Edit, &take_out, meanwhile);
        assert_eq!(notes(&seen), BTreeSet::from(["open/out.md"]));
    }
}

/// Turns sync off, unlinks the folder, and links it to the same vault again.
fn link_again(device: &mut Device, meanwhile: impl Fn(&Device)) {
    device.engine = None;
    link::set_enabled(device.vault(), false).unwrap();
    link::forget_starts(device.vault());
    link::unlink(device.vault()).unwrap();
    meanwhile(device);
    device.restart();
    let (server, vault) = (Server::Official, vault_id());
    link::join(device.vault(), &device.client, &server, &vault).unwrap();
}

#[test]
fn a_restricted_text_waits_also_after_the_vault_is_linked_again() {
    for is_waiting in [false, true] {
        for is_renamed_while_off in [false, true] {
            let world = world();
            let (mut devices, reader) = with_restricted_note(&world);
            let id = devices[1].client.device_id().unwrap();
            world.server.set_offline(id.as_str(), true);
            if is_waiting || !is_renamed_while_off {
                rename_note(&world, &mut devices[1]);
            }
            devices[1].tick();
            relocate(&devices[0], "own.md", "kept.md");
            world.settle(&mut devices[..1]);
            write(&devices[0], "own.md", OPEN);
            world.settle(&mut devices[..1]);
            world.server.set_offline(id.as_str(), false);
            if is_waiting {
                for _ in 0..10 {
                    devices[1].tick();
                    world.wait(5);
                }
            }
            let from = if is_waiting { "mine.md" } else { "own.md" };
            link_again(&mut devices[1], |device| {
                if is_renamed_while_off {
                    relocate(device, from, "again.md");
                }
            });
            let mut seen = BTreeSet::new();
            for _ in 0..30 {
                for device in &mut devices {
                    device.tick();
                    seen.extend(secrets(&reader));
                }
                world.wait(5);
            }
            let name = format!("waiting: {is_waiting}, renamed: {is_renamed_while_off}");
            assert_eq!(seen, BTreeSet::new(), "{name}");
        }
    }
}

#[test]
fn a_restricted_text_that_was_copied_out_has_no_older_versions_there() {
    for is_closed in [false, true] {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        let text = devices[1].text("closed/note.md");
        if is_closed {
            devices[1].close();
            let root = devices[1].root().to_owned();
            fs::copy(root.join("closed/note.md"), root.join("open/out.md")).unwrap();
            fs::remove_file(root.join("closed/note.md")).unwrap();
            devices[1].reopen();
        } else {
            devices[1].write("open/out.md", &text);
            devices[1].delete("closed/note.md");
        }
        world.settle(&mut devices);
        let expected = ["open/out.md None", "open/out.md Some(1)"].map(str::to_owned);
        assert_eq!(
            secrets(&reader),
            BTreeSet::from(expected),
            "closed: {is_closed}"
        );
        let versions = reader.history(&"open/out.md".parse().unwrap()).unwrap();
        assert_eq!(versions.len(), 1);
    }
}

#[test]
fn a_restricted_text_that_joins_another_shows_neither_to_more_people() {
    for is_same in [true, false] {
        let world = world();
        let (mut devices, _) = with_restricted_note(&world);
        let rules = world.server.path_rules(&vault_id());
        let own = rules.iter().find(|rule| rule.path == "own.md").unwrap();
        let client = devices[0].client.clone();
        let restrict = |rule: &mut sync::PathRule| {
            rule.restricted = true;
            if is_same {
                rule.entries.clone_from(&own.entries);
            }
        };
        client
            .change_path_rule(&vault_id(), "mine.md", restrict)
            .unwrap();
        learn_access(&world, &mut devices);
        let id = client.device_id().unwrap();
        world.server.set_offline(id.as_str(), true);
        rename_note(&world, &mut devices[0]);
        devices[0].tick();
        let other = world.device(1);
        let path = "mine.md".parse().unwrap();
        other
            .files()
            .upload(&path, b"a secret of others\n", None)
            .unwrap();
        world.server.set_offline(id.as_str(), false);
        world.settle(&mut devices);

        let seen = secrets(&devices[1].files());
        assert_eq!(seen.iter().any(|name| name.starts_with("mine.md")), is_same);
        let there = other.remote_tree().remove("mine.md").unwrap();
        assert!(there.contains("a secret of others"));
        assert!(devices[0].engine().status().waiting.is_empty());
    }
}

#[test]
fn a_restricted_folder_that_another_program_renamed_stays_restricted() {
    for who in [0, 1] {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        let root = devices[who].root().to_owned();
        fs::rename(root.join("closed"), root.join("mine")).unwrap();
        // The vault hears of the new name before the old one is known to be gone.
        devices[who].write("mine/note.md", "secret second\nmore\n");
        for _ in 0..5 {
            devices[who].tick();
            world.wait(5);
        }
        devices[who].vault().rescan().unwrap();
        world.settle(&mut devices[who..=who]);
        assert_eq!(secrets(&reader), BTreeSet::new(), "device {who}");
    }
}

#[test]
fn a_note_of_someone_else_keeps_its_readers() {
    for is_deleted in [false, true] {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        let id = devices[0].client.device_id().unwrap();
        world.server.set_offline(id.as_str(), true);
        rename_note(&world, &mut devices[0]);
        devices[0].tick();
        if is_deleted {
            devices[1].delete("own.md");
            world.settle(&mut devices[1..]);
        }
        let path = "mine.md".parse().unwrap();
        reader.upload(&path, b"words of a reader\n", None).unwrap();
        world.server.set_offline(id.as_str(), false);
        world.settle(&mut devices);
        let there = reader.download(&path, None).unwrap();
        assert_eq!(there.bytes, b"words of a reader\n", "deleted: {is_deleted}");
        let reason = |device: &mut Device| {
            let mut waiting = device.engine().status().waiting.into_iter();
            waiting.find(|file| file.path == "mine.md").unwrap().reason
        };
        assert!(reason(&mut devices[0]).contains("another name"));

        relocate(&devices[0], "mine.md", "free.md");
        world.settle(&mut devices);
        assert_eq!(secrets(&reader), BTreeSet::new(), "deleted: {is_deleted}");
        for device in &devices {
            assert_eq!(device.text("free.md"), CHANGED);
            assert_eq!(device.text("mine.md"), "words of a reader\n");
        }
    }
}

/// The rest of a note that was shared live goes on while a conflict in it waits.
#[test]
fn a_restricted_text_with_an_open_conflict_stays_out_of_an_open_note() {
    let changes: [(&str, Changes, Changes); 2] = [
        ("renamed there", &|_, _| {}, &|world, device| {
            relocate(device, "own.md", "kept.md");
            world.settle(std::slice::from_mut(device));
            write(device, "own.md", OPEN);
        }),
        (
            "renamed here",
            &|_, device| relocate(device, "own.md", "mine.md"),
            &|_, device| write(device, "mine.md", OPEN),
        ),
    ];
    for (name, here, there) in changes {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        let path = "own.md".parse().unwrap();
        write(&devices[0], "own.md", "one secret\n\nlast\n");
        world.settle(&mut devices);
        let role = Some(LiveRole::Leader);
        devices[1].engine().set_live_role(&path, role).unwrap();
        world.settle(&mut devices);
        write(&devices[0], "own.md", "their secret\n\nlast\n");
        world.settle(&mut devices[..1]);
        write(&devices[1], "own.md", "my secret\n\nlast\n");
        world.settle(&mut devices);
        devices[1].engine().set_live_role(&path, None).unwrap();
        world.settle(&mut devices);
        assert_eq!(devices[1].engine().conflicts().len(), 1, "{name}");

        let id = devices[1].client.device_id().unwrap();
        world.server.set_offline(id.as_str(), true);
        let conflict = devices[1].text("own.md");
        write(
            &devices[1],
            "own.md",
            &format!("{conflict}\ntyped secret\n"),
        );
        here(&world, &mut devices[1]);
        devices[1].tick();
        there(&world, &mut devices[0]);
        world.settle(&mut devices[..1]);
        world.server.set_offline(id.as_str(), false);
        let mut seen = BTreeSet::new();
        for _ in 0..40 {
            for device in &mut devices {
                device.tick();
                seen.extend(secrets(&reader));
            }
            world.wait(5);
        }
        assert_eq!(seen, BTreeSet::new(), "{name}");
        let mut texts = devices[1].tree().into_values();
        assert!(texts.any(|text| text.contains("typed secret")), "{name}");
        let mut sent = devices[0].tree().into_values();
        assert!(!sent.any(|text| text.contains("<<<<")), "{name}");
    }
}
