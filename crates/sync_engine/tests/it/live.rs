//! A note that several people edit at once. The tests write the text of the others into the files,
//! as the app does.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    slice,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use pretty_assertions::assert_eq;
use sync::{ContentHash, SyncPath, SyncPreferences};
use sync_engine::{Engine, EngineOptions, LiveRole, OpenNotes, Phase, Resolution, Sync, read_log};
use vault::{Revision, Vault, VaultPath};

use crate::world::{Device, World, place};

const NOTE: &str = "note.md";

fn path() -> SyncPath {
    NOTE.parse().unwrap()
}

fn set_role(device: &mut Device, role: impl Into<Option<LiveRole>>) {
    let role = role.into();
    device.engine().set_live_role(&path(), role).unwrap();
}

fn hear_missed(device: &mut Device, lines: &[&str]) {
    let lines = lines.iter().map(|line| ((*line).to_owned(), 1)).collect();
    device.engine().hear_missed(&path(), &lines);
}

fn write_all(devices: &[Device], text: &str) {
    for device in devices {
        device.write(NOTE, text);
    }
}

fn versions(device: &Device) -> usize {
    device.files().history(&path()).unwrap().len()
}

fn live(world: &World) -> [Device; 3] {
    let mut devices = [world.device(0), world.device(1), world.device(3)];
    devices[0].write(NOTE, "one\n");
    world.settle(&mut devices);
    set_role(&mut devices[0], LiveRole::Leader);
    set_role(&mut devices[1], LiveRole::Follower);
    set_role(&mut devices[2], LiveRole::Follower);
    devices
}

fn assert_all_have(devices: &[Device], text: &str) {
    for device in devices {
        assert_eq!(
            device.tree().into_values().collect::<Vec<_>>(),
            [text],
            "device {}",
            device.number
        );
        assert_eq!(device.remote_tree()[NOTE], text);
    }
}

#[test]
fn one_computer_sends_the_file_and_another_can_take_over() {
    let world = World::new();
    let mut devices = live(&world);
    let before = versions(&devices[0]);
    write_all(&devices, "one two\n");
    world.settle(&mut devices);
    assert_eq!(versions(&devices[0]), before + 1);
    assert_eq!(devices[1].remote_tree()[NOTE], "one two\n");
    assert_eq!(devices[1].engine().status().phase, Phase::UpToDate);

    // The next one has more than the first one sent, before it hears that it leads now.
    devices[0].write(NOTE, "one two three\n");
    world.settle(&mut devices[..1]);
    write_all(&devices, "one two three four\n");
    set_role(&mut devices[0], None);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    write_all(&devices[1..], "one two three four five\n");
    world.settle(&mut devices);
    assert_all_have(&devices, "one two three four five\n");
}

#[test]
fn a_computer_that_leaves_takes_what_the_others_send_after_it() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one two\n");
    devices[0].tick();
    world.wait(20);
    devices[0].tick();
    assert_eq!(devices[0].remote_tree()[NOTE], "one two\n");
    set_role(&mut devices[1], None);
    devices[0].write(NOTE, "one thr\n");
    devices[2].write(NOTE, "one thr\n");
    world.settle(&mut devices);
    assert_all_have(&devices, "one thr\n");
    assert_eq!(devices[1].engine().conflicts(), []);
}

#[test]
fn a_computer_that_leaves_late_does_not_undo_the_last_words() {
    let world = World::new();
    let mut devices = live(&world);
    devices[1].write(NOTE, "one two\n");
    devices[0].write(NOTE, "one two three\n");
    world.settle(&mut devices[..1]);
    set_role(&mut devices[0], None);
    set_role(&mut devices[1], None);
    set_role(&mut devices[2], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "one two three\n");
}

#[test]
fn the_last_one_to_leave_sends_what_it_has() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices[1..], "one two\n");
    devices[0].close();
    set_role(&mut devices[2], None);
    set_role(&mut devices[1], None);
    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].remote_tree()[NOTE], "one two\n");

    set_role(&mut devices[1], LiveRole::Follower);
    world.settle(&mut devices[1..]);
    devices[1].write(NOTE, "two\n");
    set_role(&mut devices[1], None);
    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].remote_tree()[NOTE], "two\n");
    devices[0].reopen();
    world.settle(&mut devices);
    assert_all_have(&devices, "two\n");
}

#[test]
fn what_was_written_without_a_connection_is_merged() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "first\n\nmiddle\n\nlast\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Waiting);
    devices[1].write(NOTE, "first\n\nmiddle\n\nlast, from a plane\n");
    write_all(&devices[2..], "first, changed\n\nmiddle\n\nlast\n");
    write_all(&devices[..1], "first, changed\n\nmiddle\n\nlast\n");
    world.settle(&mut devices);
    let alone = "first\n\nmiddle\n\nlast, from a plane\n";
    assert_eq!(
        devices[1].text(NOTE),
        alone,
        "nothing touches the open note"
    );
    set_role(&mut devices[0], None);
    set_role(&mut devices[1], None);
    set_role(&mut devices[2], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "first, changed\n\nmiddle\n\nlast, from a plane\n");
}

#[test]
fn a_file_that_stayed_behind_in_a_crash_replaces_nothing() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one two\n");
    world.settle(&mut devices);
    devices[0].write(NOTE, "one two three\n");
    devices[2].write(NOTE, "one two three\n");
    world.settle(&mut devices);
    devices[1].restart();
    world.settle(&mut devices);
    assert_all_have(&devices, "one two three\n");
}

#[test]
fn an_edit_from_outside_stays_when_a_computer_begins_to_lead() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "first\n\nlast\n");
    world.settle(&mut devices);

    set_role(&mut devices[0], LiveRole::Waiting);
    devices[1].write(NOTE, "first, from outside\n\nlast\n");
    world.settle(&mut devices[1..]);
    devices[0].write(NOTE, "first\n\nlast, live\n");
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices);
    assert_all_have(&devices, "first, from outside\n\nlast, live\n");

    set_role(&mut devices[0], LiveRole::Waiting);
    devices[1].write(NOTE, "first, the same words\n\nlast, live\n");
    world.settle(&mut devices[1..]);
    devices[0].write(NOTE, "first, live\n\nlast, live\n");
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices);
    assert_eq!(devices[0].engine().conflicts(), [place(NOTE)]);
    let text = devices[0].text(NOTE);
    assert!(text.contains("first, live\n") && text.contains("first, the same words\n"));

    devices[0].restart();
    assert!(devices[0].engine().capabilities().unwrap().collab);
}

/// An agent writes on the server while people share the note. It is in no room: only the file tells
/// of it.
#[test]
fn what_an_agent_writes_into_a_shared_note_stays() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one\n\ntwo\n\nlast\n");
    world.settle(&mut devices);
    let agent = world.device(2).files();
    let seen = agent.download(&path(), None).unwrap().version;
    write_all(&devices, "one, typed\n\ntwo\n\nlast\n");
    agent
        .upload(&path(), b"one\n\ntwo\n\nlast, agent\n", Some(seen))
        .unwrap();
    world.settle(&mut devices);
    let all = "one, typed\n\ntwo\n\nlast, agent\n";
    assert_eq!(devices[0].text(NOTE), all);
    assert_eq!(devices[0].remote_tree()[NOTE], all);
    // The room brings it to the others.
    write_all(&devices[1..], all);
    for device in &mut devices {
        set_role(device, None);
    }
    world.settle(&mut devices);
    assert_all_have(&devices, all);
    for device in &mut devices {
        assert_eq!(device.engine().conflicts(), []);
    }
}

#[test]
fn a_shared_note_gets_another_name() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one two\n");
    world.settle(&mut devices);
    // One time the computer that sends the file renames it, and one time another.
    for (renaming, from, to) in [(0, NOTE, "a.md"), (1, "a.md", "b.md")] {
        let text = format!("one two three {to}\n");
        for device in &devices {
            device.write(from, &text);
        }
        devices[renaming].rename(from, to);
        world.settle(&mut devices);
        for device in &devices {
            assert_eq!(
                device.tree(),
                BTreeMap::from([(to.to_owned(), text.clone())])
            );
            assert_eq!(device.remote_tree(), device.tree());
        }
        // The app does this when everyone is connected again.
        for (device, role) in
            devices
                .iter_mut()
                .zip([LiveRole::Leader, LiveRole::Follower, LiveRole::Follower])
        {
            let engine = device.engine();
            engine
                .set_live_role(&to.parse().unwrap(), role.into())
                .unwrap();
        }
        let sent = format!("{text}and more\n");
        for device in &devices {
            device.write(to, &sent);
        }
        world.settle(&mut devices);
        assert_eq!(devices[2].remote_tree()[to], sent);
        let versions = devices[0].files().history(&to.parse().unwrap()).unwrap();
        let senders = versions
            .iter()
            .filter(|version| version.checksum == Some(ContentHash::of(sent.as_bytes())));
        assert_eq!(senders.count(), 1, "only one computer sends {to}");
    }
}

#[test]
fn a_new_name_from_elsewhere_brings_no_text_into_a_shared_note() {
    let world = World::new();
    let mut devices = live(&world);
    for device in &devices[..2] {
        device.write(NOTE, "one\ntwo\n");
    }
    devices[0].rename(NOTE, "a.md");
    world.settle(&mut devices[..1]);
    devices[2].write(NOTE, "one\ntwo\nthree\n");

    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].tree()["a.md"], "one\ntwo\n");
    assert_eq!(devices[2].tree()["a.md"], "one\ntwo\nthree\n");

    // Under the old name, one computer still sees nobody else and leads there.
    set_role(&mut devices[1], None);
    set_role(&mut devices[2], LiveRole::Leader);
    world.settle(&mut devices);
    for device in &devices[..2] {
        assert_eq!(device.tree()["a.md"], "one\ntwo\n");
    }
    let name = "a.md".parse().unwrap();
    let engine = devices[2].engine();
    engine.set_live_role(&name, Some(LiveRole::Leader)).unwrap();
    world.settle(&mut devices);
    for device in &devices[1..] {
        assert_eq!(device.tree()["a.md"], "one\ntwo\nthree\n");
        assert_eq!(device.tree().len(), 1);
    }
}

/// The connection of one computer stops for a moment. The others leave, and one of them changes the
/// file before anyone sent the shared text.
#[test]
fn a_change_of_the_file_and_what_was_written_meanwhile_both_stay() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one two\n\nlast\n");
    world.settle(&mut devices[1..2]);
    devices[1].write(NOTE, "one two\n\nlast mine\n");
    set_role(&mut devices[0], None);
    set_role(&mut devices[2], None);
    devices[0].write(NOTE, "one two theirs\n\nlast\n");
    world.settle(&mut devices[..1]);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    assert_all_have(&devices, "one two theirs\n\nlast mine\n");
}

#[test]
fn a_deleted_word_does_not_come_back_with_a_late_file() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one two three\n");
    world.settle(&mut devices[1..]);
    devices[1].write(NOTE, "one three\n");
    devices[2].write(NOTE, "one three\n");
    devices[0].tick();
    world.wait(20);
    devices[0].tick();
    set_role(&mut devices[0], None);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    assert_all_have(&devices, "one three\n");
}

/// The server has what this computer typed while the note was live. The lines typed after that, in
/// the same place and without a connection, are no conflict with it.
#[test]
fn typing_goes_on_after_a_live_session_and_a_restart() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "mine 1\none\n");
    devices[0].tick();
    world.wait(20);
    devices[0].tick();
    devices[1].write(NOTE, "mine 2\nmine 1\none\n");
    devices[1].restart();
    set_role(&mut devices[0], None);
    set_role(&mut devices[2], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "mine 2\nmine 1\none\n");
}

/// Two computers without a connection both write the same line, in different places. That is no
/// line that one of them has from the other.
#[test]
fn the_same_line_in_two_places_stays_twice() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "top\n\nmiddle\n\nend\n");
    world.settle(&mut devices);
    devices[0].write(NOTE, "top\nbuy milk\n\nmiddle\nmore\n\nend\n");
    devices[1].write(NOTE, "top\n\nmiddle\nmore words\n\nend\nbuy milk\n");
    world.settle(&mut devices);
    let merged = "top\nbuy milk\n\nmiddle\nmore words\n\nend\nbuy milk\n";
    assert_all_have(&devices, merged);
}

#[test]
fn a_deletion_in_a_contested_line_waits_for_a_person() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one two\n");
    world.settle(&mut devices);
    devices[0].write(NOTE, "one\n");
    devices[1].write(NOTE, "one two three\n");
    world.settle(&mut devices);
    let conflicts = devices
        .iter_mut()
        .map(|device| device.engine().conflicts().len());
    assert_eq!(conflicts.sum::<usize>(), 1);
}

/// Another note gets the name that a shared note had, while one computer is away.
#[test]
fn a_shared_note_keeps_its_text_when_another_one_takes_its_name() {
    let world = World::new();
    let mut devices = live(&world);
    let text = "the first line of the plan\nand the second one\n";
    write_all(&devices, text);
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Waiting);
    let mine = format!("{text}written alone\n");
    devices[1].write(NOTE, &mine);
    set_role(&mut devices[0], None);
    set_role(&mut devices[2], None);
    devices[0].rename(NOTE, "old.md");
    world.settle(&mut devices[..1]);
    let another = "something else entirely\n";
    devices[0].write(NOTE, another);
    world.settle(&mut devices[..1]);
    for _ in 0..4 {
        devices[1].tick();
        world.wait(2);
    }
    let moved: SyncPath = "old.md".parse().unwrap();
    devices[1].engine().set_live_role(&moved, None).unwrap();
    world.settle(&mut devices);
    let expected = [
        (NOTE.to_owned(), another.to_owned()),
        ("old.md".to_owned(), mine),
    ];
    for device in &devices {
        assert_eq!(device.tree(), BTreeMap::from(expected.clone()));
    }
}

/// The server never had the text that everyone shared, and this computer forgets it when the app
/// closes.
#[test]
fn a_restart_before_the_merge_loses_no_text() {
    let world = World::new();
    let mut devices = live(&world);
    let shared = "one two\n\nlast\n";
    write_all(&devices, shared);
    set_role(&mut devices[1], LiveRole::Waiting);
    devices[1].write(NOTE, "one two mine\n\nlast\n");
    devices[1].tick();
    set_role(&mut devices[0], None);
    set_role(&mut devices[2], None);
    devices[0].write(NOTE, "one two theirs\n\nlast\n");
    world.settle(&mut devices[..1]);

    let has_left = devices[1].engine().has_left_shared(&path(), shared);
    assert!(has_left.unwrap());
    devices[1].restart();
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);
    let text = devices[1].text(NOTE);
    assert!(text.contains("one two mine") && text.contains("one two theirs"));
}

/// The others put another line in the place of one that everyone had, while this computer was away.
#[test]
fn a_line_that_the_others_replaced_meanwhile_is_no_conflict() {
    let world = World::new();
    let mut devices = live(&world);
    let shared = "# The plan of the week\n\nfirst\nfrom live\n\nlast\n";
    write_all(&devices, shared);
    devices[0].tick();
    world.wait(20);
    devices[0].tick();
    assert_eq!(devices[0].remote_tree()[NOTE], shared);
    let shared = "# The plan of the week\n\nfirst\nfrom live\n\nlast words\n";
    write_all(&devices, shared);
    set_role(&mut devices[1], LiveRole::Waiting);
    devices[1].write(
        NOTE,
        "# The plan of the week\n\nfirst\nfrom live\n\nlast words, mine\n",
    );
    set_role(&mut devices[2], None);
    set_role(&mut devices[0], None);
    devices[0].write(
        NOTE,
        "# The plan of the week\n\nfirst\ninstead\n\nlast words\n",
    );
    world.settle(&mut devices[..1]);

    let has_left = devices[1].engine().has_left_shared(&path(), shared);
    assert!(has_left.unwrap());
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    assert_all_have(
        &devices,
        "# The plan of the week\n\nfirst\ninstead\n\nlast words, mine\n",
    );
}

/// Someone deletes a line, and this computer writes it again. The connection of the one who sends the
/// file broke unnoticed, or this computer had already lost the others.
#[test]
fn a_line_that_was_deleted_and_is_written_again_stays() {
    let text = "# The plan of the week\n\nfirst\nagain\n\nlast\n";
    let without = text.replace("again\n", "");
    let elsewhere = without.replace("last", "last words");
    for has_lost_others in [false, true] {
        let world = World::new();
        let mut devices = live(&world);
        for shared in [text, &without] {
            write_all(&devices, shared);
            for _ in 0..2 {
                devices[0].tick();
                world.wait(20);
            }
            assert_eq!(devices[0].remote_tree()[NOTE], shared);
        }
        if has_lost_others {
            set_role(&mut devices[1], LiveRole::Waiting);
        }
        devices[1].write(NOTE, text);
        if !has_lost_others {
            set_role(&mut devices[1], None);
        }
        set_role(&mut devices[2], None);
        set_role(&mut devices[0], None);
        devices[0].write(NOTE, &elsewhere);
        world.settle(&mut devices[..1]);
        assert_eq!(devices[0].remote_tree()[NOTE], elsewhere);

        if has_lost_others {
            let has_left = devices[1].engine().has_left_shared(&path(), &without);
            assert!(has_left.unwrap());
            set_role(&mut devices[1], None);
        }
        world.settle(&mut devices);
        assert_all_have(&devices, &text.replace("last", "last words"));
    }
}

/// A computer that was away sends its change of an old file, which lacks a line of the others.
#[test]
fn a_line_that_an_old_file_lacks_was_not_deleted() {
    let old = "# The plan of the week\n\nfirst\n\nlast\n";
    let shared = "# The plan of the week\n\nfirst\nfrom live\n\nlast\n";
    let world = World::new();
    let mut devices = live(&world);
    set_role(&mut devices[2], None);
    write_all(&devices, old);
    world.settle(&mut devices);
    for device in &devices[..2] {
        device.write(NOTE, shared);
    }
    world.settle(&mut devices[..2]);
    assert_eq!(devices[0].remote_tree()[NOTE], shared);
    set_role(&mut devices[1], LiveRole::Waiting);
    set_role(&mut devices[0], None);
    devices[2].write(NOTE, &old.replace("last", "last words"));
    world.settle(&mut devices[2..]);

    let has_left = devices[1].engine().has_left_shared(&path(), shared);
    has_left.unwrap();
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    assert_all_have(&devices, &shared.replace("last", "last words"));
}

/// Someone replaced a line alone, and joins others who still have the line and wrote more.
#[test]
fn a_line_that_was_replaced_before_joining_is_no_conflict() {
    for goes_on in [false, true] {
        let world = World::new();
        let mut devices = [world.device(0)];
        let text = "# The plan of the week\n\nfirst\nfrom live\n\nlast\n";
        devices[0].write(NOTE, text);
        world.settle(&mut devices);
        let alone = text.replace("from live", "instead");
        devices[0].write(NOTE, &alone);
        world.settle(&mut devices);

        set_role(&mut devices[0], LiveRole::Waiting);
        let shared = text.replace("last", "last words");
        devices[0].engine().adopt_shared(&path(), &shared).unwrap();
        let more = if goes_on { " that count" } else { "" };
        devices[0].write(NOTE, &shared.replace("words", &format!("words{more}")));
        set_role(&mut devices[0], LiveRole::Leader);
        world.settle(&mut devices);
        let merged = alone.replace("last", &format!("last words{more}"));
        assert_all_have(&devices, &merged);
    }
}

/// The file on the server still has a line that the others replaced while this computer was away.
#[test]
fn a_line_that_was_replaced_while_someone_was_away_is_no_conflict() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    let text = "# The plan of the week\n\nfirst\n\nlast\n";
    devices[0].write(NOTE, text);
    world.settle(&mut devices);
    set_role(&mut devices[0], LiveRole::Leader);
    set_role(&mut devices[1], LiveRole::Follower);
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Waiting);

    let sent = text.replace("first\n", "first\nfrom live\n");
    devices[0].write(NOTE, &sent);
    world.settle(&mut devices[..1]);
    set_role(&mut devices[0], LiveRole::Waiting);

    let replaced = sent.replace("from live", "instead");
    let shared = replaced.replace("last", "last words");
    devices[1].write(NOTE, &shared);
    hear_missed(&mut devices[1], &["from live", "instead"]);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].text(NOTE), shared);
    assert_eq!(devices[1].remote_tree()[NOTE], shared);
}

/// Someone decided a conflict alone, and joins others who still have the markers.
#[test]
fn a_decided_conflict_does_not_come_back_with_the_shared_text() {
    let block = "<<<<<<< LOCAL\nmine\n=======\ntheirs\n>>>>>>> REMOTE\n";
    for decision in ["mine\ntheirs\n", "mine\n"] {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        let text = "# The plan of the week\n\nfirst\ntheirs\n\nlast\n";
        devices[0].write(NOTE, text);
        world.settle(&mut devices);
        let alone = text.replace("theirs\n", decision);
        devices[1].write(NOTE, &alone);
        world.settle(&mut devices);

        set_role(&mut devices[1], LiveRole::Waiting);
        let shared = text
            .replace("theirs\n", block)
            .replace("last", "last words");
        devices[1].engine().adopt_shared(&path(), &shared).unwrap();
        devices[1].write(NOTE, &shared);
        set_role(&mut devices[1], LiveRole::Leader);
        world.settle(&mut devices);
        assert_all_have(&devices, &alone.replace("last", "last words"));
        assert!(devices[1].engine().conflicts().is_empty());
    }
}

/// Someone else wrote the line that the others deleted once more, without the others.
#[test]
fn a_copy_more_than_the_shared_text_ever_had_stays() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    let text = "# The plan of the week\n\nfirst\n\nlast\n";
    devices[0].write(NOTE, text);
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Follower);
    set_role(&mut devices[1], LiveRole::Waiting);
    let twice = "# The plan of the week\n\nfirst\nmilk\n\nlast\nmilk\n";
    devices[0].write(NOTE, twice);
    world.settle(&mut devices[..1]);

    let shared = text.replace("first\n", "first\nbread\n");
    devices[1].write(NOTE, &shared);
    hear_missed(&mut devices[1], &["milk", "bread"]);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices[1..]);
    let expected = shared.replace("last\n", "last\nmilk\n");
    assert_eq!(devices[1].text(NOTE), expected);
    assert_eq!(devices[1].remote_tree()[NOTE], expected);
}

/// The one who was away replaced a line that the others had sent already.
#[test]
fn a_line_that_someone_replaced_while_away_is_no_conflict() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    let text = "# The plan of the week\n\nfirst\n\nlast\n";
    devices[0].write(NOTE, text);
    world.settle(&mut devices);
    set_role(&mut devices[0], LiveRole::Leader);
    set_role(&mut devices[1], LiveRole::Follower);
    world.settle(&mut devices);
    set_role(&mut devices[0], LiveRole::Waiting);

    let sent = text.replace("first\n", "first\nfrom live\n");
    set_role(&mut devices[1], LiveRole::Leader);
    let elsewhere = sent.replace("last", "last words");
    devices[1].write(NOTE, &elsewhere);
    world.settle(&mut devices[1..]);
    set_role(&mut devices[1], LiveRole::Waiting);

    let shared = elsewhere.replace("from live", "instead");
    devices[0].write(NOTE, &shared);
    hear_missed(&mut devices[0], &["from live", "last words"]);
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].text(NOTE), shared);
    assert_eq!(devices[0].remote_tree()[NOTE], shared);
}

/// The others deleted a line and someone wrote it again, but whoever sends the file was gone by
/// then. The shared text still has what the version without the line has.
#[test]
fn a_line_that_is_written_again_before_a_break_stays() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    let text = "# The plan of the week\n\nfirst\nagain\n\nlast\n";
    devices[0].write(NOTE, text);
    world.settle(&mut devices);
    set_role(&mut devices[0], LiveRole::Follower);
    let without = text.replace("again\n", "").replace("first", "first of all");
    let elsewhere = without.replace("last", "last words");
    for version in [&without, &elsewhere] {
        devices[1].write(NOTE, version);
        world.settle(&mut devices[1..]);
    }
    let shared = without.replace("of all\n", "of all\nagain\n");
    devices[0].write(NOTE, &shared);
    set_role(&mut devices[0], LiveRole::Waiting);
    assert!((devices[0].engine().has_left_shared(&path(), &shared)).unwrap());
    set_role(&mut devices[0], None);
    world.settle(&mut devices);
    assert_all_have(&devices, &shared.replace("last", "last words"));
}

/// Someone wrote alone, joins others who lack that, goes on at the same place and never comes back.
/// The others still get it, from the server.
#[test]
fn the_others_get_the_file_of_someone_who_is_gone_after_joining() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    let shared = "# The plan of the week\n\nfirst\n\nlast\n";
    devices[0].write(NOTE, shared);
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices[1..]);
    let alone = format!("{shared}alone\nand more\n");
    devices[0].write(NOTE, &alone);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].remote_tree()[NOTE], alone);

    set_role(&mut devices[0], LiveRole::Waiting);
    devices[0].engine().adopt_shared(&path(), shared).unwrap();
    let typed = format!("{shared}typed\n");
    for device in &devices {
        device.write(NOTE, &typed);
    }
    devices[0].close();
    world.settle(&mut devices[1..]);
    set_role(&mut devices[1], None);
    world.settle(&mut devices[1..]);
    assert_eq!(devices[1].text(NOTE), format!("{alone}typed\n"));
    assert_eq!(devices[1].engine().conflicts(), []);
}

/// This computer closes while someone else is in the middle of a word.
#[test]
fn a_word_that_came_in_half_before_a_restart_is_no_conflict() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "first\none\n");
    devices[0].tick();
    world.wait(20);
    devices[0].tick();
    devices[1].tick();
    devices[1].write(NOTE, "second typ\nfirst\none\n");
    devices[1].tick();
    devices[1].restart();
    let whole = "third\nsecond typed\nfirst\none\n";
    devices[0].write(NOTE, whole);
    devices[2].write(NOTE, whole);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].remote_tree()[NOTE], whole);
    world.settle(&mut devices);
    assert_all_have(&devices, whole);
    assert_eq!(devices[1].engine().conflicts(), []);
}

/// Two computers open a shared note again, each after an upload that the others do not have yet. One
/// of them becomes the one who sends the file, or its app crashes right after it joined.
#[test]
fn what_only_the_server_has_is_not_deleted_by_those_who_join() {
    let shared = "one, longer\n\nmiddle\n\nlast\n";
    let first = "one\n\nmiddle\n\nlast, first\n";
    let second = "one\n\nmiddle, second\n\nlast, first\n";
    let all = "one, longer\n\nmiddle, second\n\nlast, first\n";
    for leader in [0, 1] {
        for has_crash in [false, true] {
            let world = World::new();
            let mut devices = [world.device(0), world.device(1)];
            devices[0].write(NOTE, "one\n\nmiddle\n\nlast\n");
            world.settle(&mut devices);
            for (number, text) in [first, second].into_iter().enumerate() {
                devices[number].write(NOTE, text);
                world.settle(&mut devices);
                set_role(&mut devices[number], LiveRole::Waiting);
            }
            for device in &mut devices {
                device.engine().adopt_shared(&path(), shared).unwrap();
                device.write(NOTE, shared);
            }
            if has_crash {
                devices[leader].restart();
            } else {
                set_role(&mut devices[1 - leader], LiveRole::Follower);
                set_role(&mut devices[leader], LiveRole::Leader);
            }
            world.settle(&mut devices);
            assert_eq!(devices[leader].text(NOTE), all);
            assert_eq!(devices[leader].remote_tree()[NOTE], all);
            devices[1 - leader].write(NOTE, all);
            for device in &mut devices {
                set_role(device, None);
            }
            world.settle(&mut devices);
            assert_all_have(&devices, all);
        }
    }
}

/// A conflict that came while the note was shared waits for a person, also when this computer loses
/// the others for a moment or leaves them.
#[test]
fn a_conflict_in_a_shared_note_stays_here() {
    for role in [Some(LiveRole::Leader), None] {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        devices[0].write(NOTE, "one\n");
        world.settle(&mut devices);
        set_role(&mut devices[1], LiveRole::Leader);
        world.settle(&mut devices);
        devices[1].write(NOTE, "mine\n");
        devices[0].write(NOTE, "theirs\n");
        world.settle(&mut devices);
        assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);

        set_role(&mut devices[1], LiveRole::Waiting);
        set_role(&mut devices[1], LiveRole::Follower);
        set_role(&mut devices[1], role);
        world.settle(&mut devices);
        assert_eq!(devices[0].text(NOTE), "theirs\n");
        assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);
        devices[1].write(NOTE, "both\n");
        world.settle(&mut devices);
        assert_all_have(&devices, "both\n");
    }
}

/// Someone wrote alone, joins those who share the note, and leaves again before the one who sends
/// the file has merged what only the server has. That one waits for a person, or is in the middle of
/// typing.
#[test]
fn what_only_the_server_has_stays_when_the_one_who_brought_it_leaves() {
    for has_conflict in [true, false] {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        devices[0].write(NOTE, "one\n\nlast\n");
        world.settle(&mut devices);
        set_role(&mut devices[1], LiveRole::Leader);
        world.settle(&mut devices);
        if has_conflict {
            devices[1].write(NOTE, "mine\n\nlast\n");
            devices[0].write(NOTE, "theirs\n\nlast\n");
            world.settle(&mut devices);
            assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);
        }
        let shared = devices[1].text(NOTE).replace("last", "typed live\n\nlast");
        devices[1].write(NOTE, &shared);

        let alone = format!("{}alone\n", devices[0].text(NOTE));
        devices[0].write(NOTE, &alone);
        world.settle(&mut devices[..1]);
        assert_eq!(devices[0].remote_tree()[NOTE], alone);
        set_role(&mut devices[0], LiveRole::Waiting);
        devices[0].engine().adopt_shared(&path(), &shared).unwrap();
        devices[0].write(NOTE, &shared);
        set_role(&mut devices[0], LiveRole::Follower);
        devices[0].tick();

        set_role(&mut devices[0], None);
        world.settle(&mut devices[..1]);
        world.settle(&mut devices);
        let sent = devices[0].remote_tree()[NOTE].clone();
        assert!(sent.contains("alone"), "{has_conflict}: {sent}");
        assert!(!sent.contains("<<<<<<<"), "{sent}");
    }
}

/// Two people share the note, and a third one joins with a line that only the server has beside
/// that.
fn joined(world: &World) -> [Device; 2] {
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one\n\nlast\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices[1..]);
    devices[0].write(NOTE, "one\n\nlast\nalone\n");
    world.settle(&mut devices[..1]);
    let shared = "one\n\ntyped live\n\nlast\n";
    devices[1].write(NOTE, shared);
    set_role(&mut devices[0], LiveRole::Waiting);
    devices[0].engine().adopt_shared(&path(), shared).unwrap();
    devices[0].write(NOTE, shared);
    devices
}

/// Whoever keeps the file deletes a line and leaves before anyone sends that, and someone else has
/// changed the file on the server.
#[test]
fn a_line_that_was_deleted_before_leaving_does_not_come_back() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(
        NOTE,
        "the first line\n\nthe second line\n\nthe third line\n",
    );
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices[1..]);
    devices[0].write(
        NOTE,
        "another first line\n\nthe second line\n\nthe third line\n",
    );
    world.settle(&mut devices[..1]);

    devices[1].write(NOTE, "the first line\n\nthe third line\n");
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "another first line\n\nthe third line\n");
}

/// The server had a version without a line that everyone had, and then someone undid that. This
/// computer only knows the text without it.
#[test]
fn a_line_that_someone_put_back_after_it_was_sent_stays() {
    let once = "# The plan of the week\n\nfirst\nput back\n\nand then what everyone wrote about it for a long time\n\nlast\n";
    let twice = "# The plan of the week\n\nput back\nfirst\nput back\n\nand then what everyone wrote about it for a long time\n\nlast\n";
    let cases = [(false, false), (false, true), (true, true)];
    for (text, (has_more, goes_on)) in [once, twice]
        .map(|text| cases.map(|case| (text, case)))
        .concat()
    {
        let world = World::new();
        let mut devices = live(&world);
        let without = text.replacen("first\nput back\n", "first\n", 1);
        for shared in [text, &without] {
            write_all(&devices, shared);
            for _ in 0..2 {
                devices[0].tick();
                world.wait(20);
            }
            assert_eq!(devices[0].remote_tree()[NOTE], shared);
            if shared == text {
                world.settle(&mut devices);
            }
        }
        let shared = if has_more {
            without.replace("week", "week, in short")
        } else {
            without
        };
        write_all(&devices, &shared);
        set_role(&mut devices[1], LiveRole::Waiting);
        set_role(&mut devices[2], None);
        set_role(&mut devices[0], None);
        let there = text.replace("last", if goes_on { "the end" } else { "last" });
        devices[0].write(NOTE, &there);
        world.settle(&mut devices[..1]);
        assert_eq!(devices[0].remote_tree()[NOTE], there);

        devices[1]
            .engine()
            .has_left_shared(&path(), &shared)
            .unwrap();
        set_role(&mut devices[1], None);
        world.settle(&mut devices);
        let expected = if has_more {
            there.replace("week", "week, in short")
        } else {
            there
        };
        assert_all_have(&devices, &expected);
    }
}

/// A computer that never had a version in common with the server cannot tell that a line was deleted.
#[test]
fn without_a_common_version_a_missing_line_is_not_deleted() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(
        NOTE,
        "the first line\n\nthe second line\n\nthe third line\n",
    );
    world.settle(&mut devices[..1]);

    devices[1].write(NOTE, "the first line\n\nthe third line\n");
    set_role(&mut devices[1], LiveRole::Leader);
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    for device in &devices {
        assert!(device.remote_tree()[NOTE].contains("second"));
        assert!(device.text(NOTE).contains("second"));
    }
}

/// The one who leads is cut off, but the server still counts them as there. The one who joins sent
/// the file after them, and leads in the end. Sync sees the file from before it joined, either just
/// before the shared text takes its place or just after.
#[test]
fn whoever_joins_someone_who_is_cut_off_keeps_the_words_of_the_file() {
    for is_early in [false, true] {
        let world = World::new();
        let mut devices = [world.device(0)];
        let shared = "one\n\ntyped live\n\nlast\n";
        devices[0].write(NOTE, shared);
        world.settle(&mut devices);
        let alone = format!("{shared}alone\n");
        devices[0].write(NOTE, &alone);
        world.settle(&mut devices);

        set_role(&mut devices[0], LiveRole::Waiting);
        devices[0].write(NOTE, &format!("{alone}and\n"));
        if is_early {
            devices[0].tick();
        }
        devices[0].engine().adopt_shared(&path(), shared).unwrap();
        set_role(&mut devices[0], LiveRole::Follower);
        devices[0].tick();
        devices[0].write(NOTE, &format!("now\n\n{shared}"));
        set_role(&mut devices[0], LiveRole::Leader);
        world.settle(&mut devices);
        assert_eq!(devices[0].remote_tree()[NOTE], format!("now\n\n{alone}"));
    }
}

/// The app crashes after the text of the others took the place of the file. Then it opens the note
/// alone, or joins the others again and leaves them.
#[test]
fn a_crash_before_the_merge_loses_nothing_of_the_one_who_joined() {
    for joins_again in [false, true] {
        let world = World::new();
        let mut devices = joined(&world);
        devices[0].restart();
        let mut shared = devices[1].text(NOTE);
        if joins_again {
            set_role(&mut devices[0], LiveRole::Waiting);
            shared = shared.replace("typed live", "typed live, and more");
            devices[1].write(NOTE, &shared);
            devices[0].engine().adopt_shared(&path(), &shared).unwrap();
            devices[0].write(NOTE, &shared);
            set_role(&mut devices[0], LiveRole::Follower);
            devices[0].tick();
            set_role(&mut devices[0], None);
        }
        world.settle(&mut devices[..1]);
        let all = format!("{shared}alone\n");
        assert_eq!(devices[0].remote_tree()[NOTE], all);
        assert_eq!(devices[0].text(NOTE), all);
        world.settle(&mut devices);
        assert_all_have(&devices, &all);
    }
}

/// The one who sends the file merges a line at the same time as the one who brought it leaves. What
/// was merged gets to that one in time or not, and the last words of that one get to the others.
#[test]
fn a_merge_at_the_moment_of_leaving_repeats_no_words() {
    for (merges_first, has_heard) in [(true, true), (true, false), (false, false)] {
        let world = World::new();
        let mut devices = joined(&world);
        set_role(&mut devices[0], LiveRole::Follower);
        devices[0].tick();
        if merges_first {
            world.settle(&mut devices[1..]);
            assert!(devices[1].remote_tree()[NOTE].contains("alone"));
        }
        if has_heard {
            devices[0].write(NOTE, &devices[1].text(NOTE));
        }
        let add = |device: &Device| {
            let text = device.text(NOTE);
            device.write(NOTE, &text.replace("typed live", "typed live\nlast words"));
        };
        add(&devices[0]);
        set_role(&mut devices[0], None);
        devices[0].tick();
        add(&devices[1]);
        if !merges_first {
            world.settle(&mut devices[1..]);
        }
        world.settle(&mut devices);
        assert_all_have(&devices, "one\n\ntyped live\nlast words\n\nlast\nalone\n");
    }
}

/// The one who sent the file until now sends it once more after leaving. The next one has written
/// something by then, and leaves as well.
#[test]
fn the_next_to_lead_keeps_its_words_when_it_leaves_at_once() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "one\n\ntogether\n");
    set_role(&mut devices[0], None);
    set_role(&mut devices[2], None);
    set_role(&mut devices[1], LiveRole::Leader);
    devices[1].write(NOTE, "one\n\nalone\n\ntogether\n");
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "one\n\nalone\n\ntogether\n");
}

/// A conflict came up after the sharing ended, so nobody else knows of it. Two people write the same
/// elsewhere in the note, which looks like the text of someone who decided the conflict.
#[test]
fn nobody_else_decides_a_conflict_that_only_this_computer_has() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one\n\nmiddle\n\nlast\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    devices[1].write(NOTE, "mine\n\nmiddle\n\nlast\n");
    devices[1].restart();
    devices[0].write(NOTE, "theirs\n\nmiddle\n\nlast\n");
    world.settle(&mut devices[..1]);
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);

    let text = devices[1].text(NOTE).replace("last", "last word");
    devices[1].write(NOTE, &text);
    devices[0].write(NOTE, "theirs\n\nmiddle\n\nlast word\n");
    world.settle(&mut devices);
    assert_eq!(devices[1].text(NOTE), text);
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);
}

/// While a conflict waits for a person, nobody else merges what comes to the server.
#[test]
fn an_undecided_conflict_does_not_keep_other_words_out_of_a_shared_note() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one\n\nlast\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    devices[1].write(NOTE, "mine\n\nlast\n");
    devices[0].write(NOTE, "theirs\n\nlast\n");
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);

    devices[0].write(NOTE, "theirs\n\nlast\n\nalone\n");
    world.settle(&mut devices);
    let shared = devices[1].text(NOTE);
    assert!(shared.contains("alone"), "{shared}");
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);
}

/// The one who sends the file leaves while a conflict waits, or the apps of those who shared the
/// note crash. Whoever still has the text with the markers knows that they are no words.
#[test]
fn the_markers_of_a_shared_conflict_never_get_to_the_server() {
    for has_crash in [false, true] {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1), world.device(3)];
        devices[0].write(NOTE, "one\n\nlast\n");
        world.settle(&mut devices);
        set_role(&mut devices[1], LiveRole::Leader);
        set_role(&mut devices[2], LiveRole::Follower);
        world.settle(&mut devices);
        write_all(&devices[1..], "mine\n\nlast\n");
        devices[0].write(NOTE, "theirs\n\nlast\n");
        world.settle(&mut devices);
        let shared = devices[1].text(NOTE).replace("last", "last\n\ntyped live");
        write_all(&devices[1..], &shared);
        devices[2].tick();

        if has_crash {
            devices[1].restart();
            devices[2].restart();
        } else {
            set_role(&mut devices[1], None);
            set_role(&mut devices[2], LiveRole::Leader);
        }
        world.settle(&mut devices);
        let text = "first\ntheirs\n\nlast\n\ntyped live\n";
        devices[0].write(NOTE, text);
        world.settle(&mut devices);
        assert_eq!(devices[0].remote_tree()[NOTE], text);
        for device in &mut devices[1..] {
            assert_eq!(device.text(NOTE), format!("first\n{shared}"));
            assert_eq!(device.engine().conflicts(), [place(NOTE)]);
        }

        set_role(&mut devices[2], None);
        let decided = "first\nmine\n\nlast\n\ntyped live\n";
        devices[2].write(NOTE, decided);
        world.settle(&mut devices);
        assert_all_have(&devices, decided);
        for device in &mut devices {
            assert_eq!(device.engine().conflicts(), []);
        }
    }
}

/// A shared note in which someone types all the time.
struct Typing {
    file: PathBuf,
    is_unsaved: Arc<AtomicBool>,
    saves: Arc<AtomicUsize>,
}

impl OpenNotes for Typing {
    fn has_unsaved(&self, _: &VaultPath) -> bool {
        self.is_unsaved.load(Ordering::Relaxed)
    }

    fn save(&self, _: &VaultPath) {
        let text = fs::read_to_string(&self.file).unwrap();
        fs::write(&self.file, format!("{text}saved\n")).unwrap();
        self.is_unsaved.store(false, Ordering::Relaxed);
        self.saves.fetch_add(1, Ordering::Relaxed);
    }

    fn has_reached_others(&self, _: &VaultPath, _: Revision) -> bool {
        true
    }
}

#[test]
fn a_shared_note_is_saved_only_when_something_new_has_to_come_in() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one\n\nlast\n");
    world.settle(&mut devices);
    let is_unsaved = Arc::new(AtomicBool::new(false));
    let saves = Arc::new(AtomicUsize::new(0));
    let file = devices[1].root().join(NOTE);
    let (unsaved, count) = (is_unsaved.clone(), saves.clone());
    devices[1].notes = Arc::new(move || {
        Box::new(Typing {
            file: file.clone(),
            is_unsaved: unsaved.clone(),
            saves: count.clone(),
        })
    });
    devices[1].restart();
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);

    is_unsaved.store(true, Ordering::Relaxed);
    for _ in 0..10 {
        devices[1].tick();
        world.wait(2);
    }
    assert_eq!(saves.load(Ordering::Relaxed), 0);
    devices[0].write(NOTE, "first\none\n\nlast\n");
    world.settle(&mut devices[..1]);
    for _ in 0..10 {
        devices[1].tick();
        world.wait(2);
    }
    assert_eq!(saves.load(Ordering::Relaxed), 1);
    assert_eq!(devices[1].text(NOTE), "first\none\n\nlast\nsaved\n");
}

/// The app takes its time to save, and tells when it was asked.
struct Slow {
    is_unsaved: Arc<AtomicBool>,
    asked: mpsc::Sender<()>,
    saved: Mutex<mpsc::Receiver<()>>,
}

impl OpenNotes for Slow {
    fn has_unsaved(&self, _: &VaultPath) -> bool {
        self.is_unsaved.load(Ordering::Relaxed)
    }

    fn save(&self, _: &VaultPath) {
        self.asked.send(()).unwrap();
        self.saved.lock().unwrap().recv_timeout(LONG).unwrap();
    }

    fn has_reached_others(&self, _: &VaultPath, _: Revision) -> bool {
        true
    }
}

const LONG: Duration = Duration::from_secs(20);

#[test]
fn the_app_writes_and_closes_while_sync_waits_for_a_save() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "one\n");
    world.settle(&mut devices);
    let [mut other, mut device] = devices;
    let is_unsaved = Arc::new(AtomicBool::new(false));
    let (ask, asked) = mpsc::channel();
    let (save, saved) = mpsc::channel();
    let files = device.files();
    device.restart();
    let vault = device.vault().clone();
    let engine = Engine::open(EngineOptions {
        vault: vault.clone(),
        files,
        preferences: SyncPreferences::default(),
        notes: Box::new(Slow {
            is_unsaved: is_unsaved.clone(),
            asked: ask,
            saved: Mutex::new(saved),
        }),
        uploads_at_once: 1,
    });
    let sync = Sync::start(engine.unwrap()).unwrap();
    device.close();
    let leads = sync.run(|engine| engine.set_live_role(&path(), Some(LiveRole::Leader)));
    leads.recv_blocking().unwrap().unwrap();

    is_unsaved.store(true, Ordering::Relaxed);
    other.write(NOTE, "first\none\n");
    world.settle(std::slice::from_mut(&mut other));
    sync.sync_now();
    asked.recv_timeout(LONG).unwrap();

    let since = Instant::now();
    let changes = sync.changes();
    let file = vault.read_bytes(&place(NOTE)).unwrap();
    let typed = "one\ntyped\n";
    let note = place(NOTE);
    vault
        .replace(&note, file.revision, typed.as_bytes())
        .unwrap();
    drop(sync.status());
    read_log(&vault).unwrap();
    drop((sync, vault));
    let (vault, _events) = Vault::open_unwatched(device.root()).unwrap();
    assert!(since.elapsed() < Duration::from_secs(1));

    save.send(()).unwrap();
    while changes.recv_blocking().is_ok() {}
    let file = vault.read_bytes(&place(NOTE)).unwrap();
    assert_eq!(file.bytes, typed.as_bytes());
}

/// One computer loses the others, goes on alone in the lines that everyone had, and closes the app.
/// Its own lines from before are on the server, but not in what it last agreed on with it.
#[test]
fn lines_that_everyone_had_are_no_conflict_after_a_restart() {
    for closes in [false, true] {
        let world = World::new();
        let mut devices = live(&world);
        write_all(&devices, "one\n\nmine 1\nmine 2\n");
        set_role(&mut devices[1], LiveRole::Waiting);
        world.settle(&mut devices[..1]);
        devices[1].write(NOTE, "one\n\nmine 1, changed\nother words\n");
        if closes {
            set_role(&mut devices[1], None);
        }
        devices[1].restart();
        write_all(&devices[..1], "one, theirs\n\nmine 1\nmine 2\n");
        write_all(&devices[2..], "one, theirs\n\nmine 1\nmine 2\n");
        world.settle(&mut devices);
        assert_all_have(
            &devices[..2],
            "one, theirs\n\nmine 1, changed\nother words\n",
        );
    }
}

/// The app closes with the text that everyone has. The others send it only after that, and go on.
#[test]
fn a_shared_text_that_others_send_after_a_restart_is_no_conflict() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(
        &devices,
        "one\n\nmine 1\nmine 2\n\nthe others wrote this line\n",
    );
    devices[1].tick();
    set_role(&mut devices[1], None);
    devices[1].restart();
    world.settle(&mut devices[..1]);
    let newer = "one\n\nother words\n\nthe others wrote this line\n";
    write_all(&devices[..1], newer);
    write_all(&devices[2..], newer);
    world.settle(&mut devices[..1]);
    world.settle(&mut devices);
    assert_all_have(&devices, newer);
    for device in &mut devices {
        assert_eq!(device.engine().conflicts(), []);
    }
}

/// The app closes right after a line of the others came in, before sync looked at the file. The
/// others put another line above it, which has words of the line that it replaced.
#[test]
fn a_line_that_came_in_just_before_the_app_closed_is_no_conflict() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "the first words of it\nlast\n");
    world.settle(&mut devices);
    write_all(&devices, "instead\nlast\n");
    devices[1].restart();
    let newer = "the other words\ninstead\nlast\n";
    write_all(&devices[..1], newer);
    write_all(&devices[2..], newer);
    world.settle(&mut devices[..1]);
    world.settle(&mut devices);
    assert_all_have(&devices, newer);
    assert_eq!(devices[1].engine().conflicts(), []);
}

/// A conflict can wait for hours. Until then the rest of the note goes both ways.
#[test]
fn a_conflict_that_came_up_alone_does_not_stop_the_rest_of_the_note() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, "top\n\none\n\nend\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], LiveRole::Leader);
    world.settle(&mut devices);
    devices[1].write(NOTE, "top\n\nmine\n\nend\n");
    devices[1].restart();
    devices[0].write(NOTE, "top\n\ntheirs\n\nend\n");
    world.settle(&mut devices[..1]);
    world.settle(&mut devices);
    assert_eq!(devices[1].engine().conflicts(), [place(NOTE)]);

    let open = "<<<<<<< LOCAL\nmine\n=======\ntheirs\n>>>>>>> REMOTE\n";
    for round in 1..4 {
        let there = devices[0].text(NOTE);
        devices[0].write(NOTE, &format!("their line {round}\n{there}"));
        let here = devices[1].text(NOTE);
        devices[1].write(NOTE, &format!("{here}my line {round}\n"));
        world.settle(&mut devices);
    }
    let top = "their line 3\ntheir line 2\ntheir line 1\ntop\n";
    let end = "end\nmy line 1\nmy line 2\nmy line 3\n";
    assert_eq!(devices[1].text(NOTE), format!("{top}\n{open}\n{end}"));
    let sent = versions(&devices[0]);
    world.settle(&mut devices);
    assert_eq!(versions(&devices[0]), sent);

    devices[0].write(NOTE, &format!("{top}\ntheirs too\n\n{end}"));
    let here = devices[1].text(NOTE);
    devices[1].write(NOTE, &format!("{here}more\n"));
    world.settle(&mut devices);
    assert_eq!(
        devices[0].text(NOTE),
        format!("{top}\ntheirs too\n\n{end}more\n")
    );

    let decided = devices[1]
        .engine()
        .resolve(&place(NOTE), Resolution::KeepRemote);
    decided.unwrap();
    world.settle(&mut devices);
    assert_all_have(&devices, &format!("{top}\ntheirs too\n\n{end}more\n"));
}

/// The first computer keeps the file of a shared note, and the second one leaves and writes alone.
/// The first one gives the file away when the other comes back, and gets it again at once.
fn come_back(world: &World, alone: &str, shared: &str, closes: bool) -> [Device; 3] {
    let mut devices = live(world);
    write_all(&devices, "top\n\nend\n");
    world.settle(&mut devices);
    write_all(&devices, "top\n\nfirst\n\nend\n");
    world.settle(&mut devices);
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    devices[1].write(NOTE, alone);
    world.settle(&mut devices[1..2]);
    devices[0].write(NOTE, shared);
    set_role(&mut devices[0], LiveRole::Follower);
    if closes {
        devices[0].restart();
    }
    set_role(&mut devices[0], LiveRole::Leader);
    devices
}

#[test]
fn who_comes_back_and_goes_on_at_the_same_place_makes_no_conflict() {
    let world = World::new();
    let alone = "top\n\nalone 1\nalone 2\nfirst\n\nend\n";
    let shared = "top\n\nagain 3\nfirst\n\nend\n";
    let mut devices = come_back(&world, alone, shared, false);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].engine().conflicts(), []);
    assert_eq!(
        devices[0].text(NOTE),
        "top\n\nalone 1\nalone 2\nagain 3\nfirst\n\nend\n"
    );
}

/// What the app saw before it closed is not known any more, so nothing is proved.
#[test]
fn a_restart_before_the_file_comes_back_leaves_the_decision_to_a_person() {
    let world = World::new();
    let alone = "top\n\nalone 1\nfirst\n\nend\n";
    let shared = "top\n\nagain 3\nfirst\n\nend\n";
    let mut devices = come_back(&world, alone, shared, true);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].engine().conflicts(), [place(NOTE)]);
}

#[test]
fn a_line_that_both_wrote_is_there_once() {
    let world = World::new();
    let alone = "top\n\nmilk\nbread\nfirst\n\nend\n";
    let shared = "top\n\nmilk\neggs\nfirst\n\nend\n";
    let mut devices = come_back(&world, alone, shared, false);
    world.settle(&mut devices[..1]);
    let text = devices[0].text(NOTE);
    assert_eq!(text.matches("milk").count(), 1);
    assert!(text.contains("bread") && text.contains("eggs"), "{text}");
}

/// The one who was away still has a line that was written and deleted in the room.
#[test]
fn a_line_that_was_deleted_in_the_room_is_not_taken_for_a_new_one() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "top\n\nend\n");
    world.settle(&mut devices);
    write_all(&devices, "top\n\nfirst\n\nend\n");
    world.settle(&mut devices);
    write_all(&devices, "top\n\nin the room\nfirst\n\nend\n");
    devices[0].tick();
    set_role(&mut devices[1], None);
    devices[0].write(NOTE, "top\n\nagain 3\nfirst\n\nend\n");
    world.settle(&mut devices[1..2]);
    devices[1].write(NOTE, "top\n\nalone 1\nin the room\nfirst\n\nend\n");
    world.settle(&mut devices[1..2]);
    set_role(&mut devices[0], LiveRole::Follower);
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices[..1]);
    assert_eq!(
        devices[0].text(NOTE),
        "top\n\nalone 1\nagain 3\nfirst\n\nend\n"
    );
}

/// The file with a line of the room can get to the server before the line gets here.
#[test]
fn a_line_that_comes_late_from_the_room_is_there_once() {
    let world = World::new();
    let alone = "top\n\nalone 1\nfirst\n\nend\n";
    let shared = "top\n\nagain 3\nfirst\n\nend\n";
    let mut devices = come_back(&world, alone, shared, false);
    for _ in 0..5 {
        devices[0].tick();
        world.wait(1);
    }
    let all = "top\n\nalone 1\nagain 3\nfirst\n\nend\n";
    assert_eq!(devices[0].text(NOTE), shared);
    devices[0].write(NOTE, all);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].engine().conflicts(), []);
    assert_eq!(devices[0].text(NOTE), all);
}

/// Someone who writes alone all the time does not keep the text of the others from the server.
#[test]
fn who_writes_alone_without_a_pause_does_not_hold_back_the_others() {
    let world = World::new();
    let shared = "top\n\nagain 3\nfirst\n\nend\nlast words\n";
    let alone = "top\n\nalone 0\nfirst\n\nend\n";
    let mut devices = come_back(&world, alone, shared, false);
    for second in 1..60 {
        if second % 5 == 0 {
            let more = format!("alone {second}\nfirst\n");
            let text = devices[1].text(NOTE).replacen("first\n", &more, 1);
            devices[1].write(NOTE, &text);
        }
        for device in &mut devices[..2] {
            device.tick();
        }
        world.wait(1);
        if devices[0].remote_tree()[NOTE].contains("last words") {
            return;
        }
    }
    panic!("the others wait: {:?}", devices[0].text(NOTE));
}

#[test]
fn who_leaves_while_the_file_waits_for_the_room_still_sends_it() {
    for closes in [false, true] {
        let world = World::new();
        let alone = "top\n\nalone 1\nfirst\n\nend\n";
        let shared = "top\n\nagain 3\nfirst\n\nend\nlast words\n";
        let mut devices = come_back(&world, alone, shared, false);
        for _ in 0..5 {
            devices[0].tick();
            world.wait(1);
        }
        assert_eq!(devices[0].remote_tree()[NOTE], alone);
        set_role(&mut devices[0], None);
        if closes {
            devices[0].restart();
        }
        world.settle(&mut devices[..1]);
        if !devices[0].engine().conflicts().is_empty() {
            let decided = devices[0]
                .engine()
                .resolve(&place(NOTE), Resolution::KeepLocal);
            decided.unwrap();
            world.settle(&mut devices[..1]);
        }
        let there = devices[0].remote_tree().remove(NOTE).unwrap();
        assert!(there.contains("again 3"), "{there}");
        assert!(there.contains("last words"), "{there}");
    }
}

/// The first computer keeps the file. Someone deletes a line, and it is written again before the
/// server gets the text without it. The second computer left in between and writes alone.
fn write_again(world: &World, again: &str, alone: &str) -> [Device; 3] {
    let mut devices = live(world);
    write_all(&devices, "top\n\nfirst\n\nend\n");
    world.settle(&mut devices);
    write_all(&devices, "top\n\nend\n");
    devices[0].tick();
    set_role(&mut devices[1], None);
    devices[0].write(NOTE, again);
    devices[0].tick();
    world.settle(&mut devices[1..2]);
    devices[1].write(NOTE, alone);
    world.settle(&mut devices[1..2]);
    assert_eq!(devices[1].remote_tree()[NOTE], alone);
    devices
}

#[test]
fn a_line_that_was_written_again_in_the_room_stays() {
    let same = "top\n\nfirst\n\nend\n";
    let more = "top\nagain 3\n\nfirst\n\nend\n";
    for again in [same, more] {
        for leaves in [false, true] {
            let world = World::new();
            let mut devices = write_again(&world, again, "top\nalone 1\n\nend\n");
            devices[1].write(NOTE, "top\nalone 1\nalone 2\n\nend\n");
            world.settle(&mut devices[1..2]);
            if leaves {
                set_role(&mut devices[0], None);
            } else {
                set_role(&mut devices[0], LiveRole::Follower);
                set_role(&mut devices[0], LiveRole::Leader);
            }
            world.settle(&mut devices[..1]);
            let text = devices[0].text(NOTE);
            for line in ["first", "alone 1", "alone 2"] {
                assert_eq!(text.matches(line).count(), 1, "{leaves} {text}");
            }
            assert_eq!(text.contains("again 3"), again == more, "{text}");
        }
    }
}

/// Both changed the last line with a word in common, so nothing proves where the new one was written.
#[test]
fn a_line_that_was_written_again_stays_when_the_start_is_a_guess() {
    let world = World::new();
    let mut devices = write_again(
        &world,
        "top\n\nfirst\n\nend here too\n",
        "top\n\nfirst\n\nend there\n",
    );
    devices[1].write(NOTE, "top\n\nend there too\n");
    world.settle(&mut devices[1..2]);
    set_role(&mut devices[0], LiveRole::Follower);
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices[..1]);
    let text = devices[0].text(NOTE);
    for line in ["first", "end here too", "end there too"] {
        assert_eq!(text.matches(line).count(), 1, "{text}");
    }
}

#[test]
fn a_line_that_came_back_is_not_repeated_when_the_server_still_has_it() {
    let world = World::new();
    let mut devices = write_again(
        &world,
        "top\n\nfirst\nagain 3\n\nend\n",
        "top\n\nalone 1\nfirst\n\nend\n",
    );
    set_role(&mut devices[0], LiveRole::Follower);
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].engine().conflicts(), []);
    assert_eq!(
        devices[0].text(NOTE),
        "top\n\nalone 1\nfirst\nagain 3\n\nend\n"
    );
}

/// Once the server has the line again, others can delete it like any other.
#[test]
fn a_line_that_came_back_and_was_sent_can_be_deleted() {
    let world = World::new();
    let again = "top\n\nfirst\n\nend\nlast\n";
    let mut devices = live(&world);
    write_all(&devices, "top\n\nfirst\n\nend\n");
    world.settle(&mut devices);
    write_all(&devices, "top\n\nend\n");
    devices[0].tick();
    write_all(&devices, again);
    world.settle(&mut devices);
    set_role(&mut devices[1], None);
    world.settle(&mut devices);
    devices[1].write(NOTE, "top\n\nend\nlast\n");
    world.settle(&mut devices[1..2]);
    set_role(&mut devices[0], LiveRole::Follower);
    set_role(&mut devices[0], LiveRole::Leader);
    world.settle(&mut devices[..1]);
    assert_eq!(devices[0].text(NOTE), "top\n\nend\nlast\n");
}

#[test]
fn who_leaves_before_looking_at_the_last_file_makes_no_conflict() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "bacone\ntwo\n");
    world.settle(&mut devices[..1]);
    set_role(&mut devices[0], None);
    devices[1].write(NOTE, "dbacone\ntwo\n");
    let held = vec![ContentHash::of(b"bacone\ntwo\n")];
    devices[1].engine().hear_held(&path(), held);
    set_role(&mut devices[1], None);
    set_role(&mut devices[2], None);
    world.settle(&mut devices);
    assert_all_have(&devices, "dbacone\ntwo\n");
}

#[test]
fn what_others_had_before_the_app_was_killed_is_not_new() {
    let world = World::new();
    let mut devices = live(&world);
    write_all(&devices, "Akept last\n\nB\n\nC\n");
    world.settle(&mut devices);
    write_all(&devices, "Akept EVENlast\n\nB\n\nC\n");
    world.settle(&mut devices[1..2]);
    devices[1].restart();
    world.settle(&mut devices[..1]);
    devices[1].write(NOTE, "Akept EVENlast\n\nB\n\nC mine\n");
    for device in [0, 2] {
        devices[device].write(NOTE, "Akept EVENSERVERlast\n\nB\n\nC\n");
    }
    world.settle(&mut devices[..1]);
    world.settle(&mut devices);
    let text = devices[1].text(NOTE);
    assert_eq!(text, "Akept EVENSERVERlast\n\nB\n\nC mine\n");
}

/// Others change a line while this computer is away, and every word of the new one was
/// somewhere else in the shared text.
#[test]
fn a_line_made_of_words_that_everyone_had_is_new() {
    let sent = "# The plan of the week\n\nbuy milk\nget bread\nbuy milk and bread\n\nlast\n";
    let shared = &sent.replace("last", "last words");
    for (from, to) in [
        ("get bread\n", "buy bread\n"),
        ("get bread\n", "bread get\n"),
        ("get bread\n", "get bread\nbuy bread\n"),
    ] {
        let world = World::new();
        let mut devices = live(&world);
        write_all(&devices, sent);
        devices[0].tick();
        world.wait(20);
        devices[0].tick();
        assert_eq!(devices[0].remote_tree()[NOTE], sent);
        write_all(&devices, shared);
        devices[1].tick();
        set_role(&mut devices[1], LiveRole::Waiting);
        devices[1].write(NOTE, &shared.replace("words", "words, mine"));
        set_role(&mut devices[2], None);
        set_role(&mut devices[0], None);
        let theirs = shared.replace(from, to);
        devices[0].write(NOTE, &theirs);
        world.settle(&mut devices[..1]);

        let has_left = devices[1].engine().has_left_shared(&path(), shared);
        assert!(has_left.unwrap());
        set_role(&mut devices[1], LiveRole::Leader);
        world.settle(&mut devices);
        assert_all_have(&devices, &theirs.replace("words", "words, mine"));
    }
}

/// The server comes back from a backup, and someone changes the note before this device is there.
#[test]
fn a_shared_note_keeps_its_text_when_the_server_goes_back() {
    for role in [Some(LiveRole::Leader), Some(LiveRole::Follower), None] {
        let world = World::new();
        let mut devices = [world.device(0), world.device(1)];
        devices[0].write("note.md", "# Title\n\none\n");
        world.settle(&mut devices);
        let backup = world.server.fork(world.clock.clone());
        set_role(&mut devices[0], LiveRole::Leader);
        devices[0].write("note.md", "# Title\n\none\nnewer\n");
        world.settle(&mut devices);
        set_role(&mut devices[0], LiveRole::Waiting);

        world.server.go_back_to(&backup);
        let mut third = world.device(2);
        world.settle(slice::from_mut(&mut third));
        third.write("note.md", "# Title changed\n\none\n");
        world.settle(slice::from_mut(&mut third));
        devices[0].engine().server_changed();
        set_role(&mut devices[0], role);
        world.settle(&mut devices[..1]);
        for _ in 0..20 {
            devices[0].tick();
            world.wait(10);
        }
        assert!(devices[0].text("note.md").contains("newer\n"), "{role:?}");
        set_role(&mut devices[0], None);
        world.settle(&mut devices[..1]);
        world.settle(slice::from_mut(&mut third));
        let text = third.text("note.md");
        assert_eq!(text, "# Title changed\n\none\nnewer\n", "{role:?}");
        assert_eq!(devices[0].text("note.md"), text, "{role:?}");
    }
}
