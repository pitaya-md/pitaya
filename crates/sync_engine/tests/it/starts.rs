//! The texts that notes had before a change that the server lacks.

use pretty_assertions::assert_eq;
use rusqlite::Connection;
use sync::VaultKey;
use sync_engine::link;

use crate::world::{Device, World};

const NOTE: &str = "note.md";
const TEXT: &str = "top\n\nmiddle\n\nend\n";
const MINE: &str = "top mine\n\nmiddle\n\nend\n";

fn set_offline(world: &World, device: &Device, is_offline: bool) {
    let id = device.client.device_id().unwrap();
    world.server.set_offline(id.as_str(), is_offline);
}

/// Two devices, and the second one changed the note without the server.
fn changed_alone(world: &World) -> [Device; 2] {
    let mut devices = [world.device(0), world.device(1)];
    devices[0].write(NOTE, TEXT);
    world.settle(&mut devices);
    set_offline(world, &devices[1], true);
    devices[1].write(NOTE, MINE);
    devices[1].tick();
    assert_eq!(devices[1].starts(), 1);
    devices
}

/// The server keeps 50 versions of a file. Another computer that saves more often than that during
/// an absence must not take away the text that both started from.
#[test]
fn an_absence_of_more_than_fifty_versions_still_merges() {
    let world = World::new();
    let mut devices = changed_alone(&world);
    devices[1].rename(NOTE, "moved.md");
    devices[1].tick();
    assert_eq!(devices[1].starts(), 1);
    devices[1].restart();
    for number in 0..55 {
        devices[0].write(NOTE, &TEXT.replace("end", &format!("end {number}")));
        world.settle(&mut devices[..1]);
    }
    set_offline(&world, &devices[1], false);
    world.settle(&mut devices);
    let merged = MINE.replace("end", "end 54");
    for device in &mut devices {
        assert_eq!(
            device.tree(),
            [("moved.md".to_owned(), merged.clone())].into()
        );
        assert_eq!(device.engine().conflicts(), []);
        assert_eq!(device.starts(), 0);
    }
}

/// Notes made from one template begin with the same text.
#[test]
fn a_text_stays_while_one_of_the_equal_notes_waits() {
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    for note in [NOTE, "same.md", "gone.md"] {
        devices[0].write(note, TEXT);
    }
    world.settle(&mut devices);
    devices[1].write("same.md", MINE);
    devices[1].write("same.md", TEXT);
    devices[1].tick();
    world.wait(4);
    devices[1].write(NOTE, MINE);
    devices[1].tick();
    assert_eq!(devices[1].starts(), 1);
    devices[1].delete("gone.md");
    devices[1].tick();
    assert_eq!(devices[1].starts(), 1);
    world.settle(&mut devices);
    assert_eq!(devices[0].text(NOTE), MINE);
    assert_eq!(devices[1].starts(), 0);
}

#[test]
fn a_text_that_another_key_closed_leaves_the_merge_to_the_server() {
    let world = World::new();
    let mut devices = changed_alone(&world);
    let sealed = VaultKey::generate().unwrap().seal(TEXT.as_bytes()).unwrap();
    let state = Connection::open(devices[1].root().join(".pitaya/sync.db")).unwrap();
    let changed = state.execute("UPDATE start SET sealed = ?1", [sealed]);
    assert_eq!(changed.unwrap(), 1);
    drop(state);
    devices[0].write(NOTE, &TEXT.replace("end", "end 1"));
    world.settle(&mut devices[..1]);
    set_offline(&world, &devices[1], false);
    world.settle(&mut devices);
    assert_eq!(devices[1].text(NOTE), MINE.replace("end", "end 1"));
    assert_eq!(devices[1].engine().conflicts(), []);
}

#[test]
fn nothing_is_kept_of_a_deleted_note_or_after_sync() {
    let world = World::new();
    let mut devices = changed_alone(&world);
    devices[1].delete(NOTE);
    devices[1].tick();
    assert_eq!(devices[1].starts(), 0);

    let world = World::new();
    let devices = changed_alone(&world);
    link::forget_starts(devices[1].vault());
    assert_eq!(devices[1].starts(), 0);
}
