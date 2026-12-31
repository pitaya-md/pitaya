use std::sync::Arc;

use pretty_assertions::assert_eq;
use sync::{EventId, SyncPath};
use sync_client::{Error, HttpTransport, ServerEvent, SystemClock, VaultFiles};
use sync_test_server::{Faults, TestServer};

use crate::setup::{PASSWORD, Setup, connected, new_files, password};

fn path(text: &str) -> SyncPath {
    text.parse().unwrap()
}

fn exercise(files: &VaultFiles) {
    let note = path("Diário/a +b&c%20.md");
    let first = files.upload(&note, b"one", Some(0)).unwrap();
    let refused = files.upload(&note, b"other", Some(0));
    assert!(matches!(refused, Err(Error::VersionConflict)));
    let second = files.upload(&note, b"two", Some(first.version)).unwrap();

    let info = files.info(&note).unwrap().unwrap();
    assert_eq!((info.version, info.deleted), (second.version, false));
    let current = files.download(&note, None).unwrap();
    assert_eq!(
        (&*current.bytes, current.version),
        (&b"two"[..], second.version)
    );
    assert_eq!(Some(current.hash), info.checksum);
    let older = files.download(&note, Some(first.version)).unwrap();
    assert_eq!(older.bytes, b"one");
    assert_eq!(files.history(&note).unwrap().len(), 2);

    let moved = path("moved.md");
    files.rename(&note, &moved, None).unwrap();
    let mut arrived = Vec::new();
    files
        .download_many(&[moved.clone(), note.clone()], |path, content| {
            arrived.push((path, content.ok().map(|content| content.bytes)));
        })
        .unwrap();
    assert_eq!(
        arrived,
        [(moved.clone(), Some(b"two".to_vec())), (note, None)]
    );

    let index = files.list().unwrap();
    assert_eq!(index.files.items[0].path, moved);
    let changes = files.changes(Some(EventId(0)), 100).unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes.last_event, index.latest_event);
    let version = index.files.items[0].version;
    assert!(matches!(
        files.delete(&moved, Some(version + 7)),
        Err(Error::VersionConflict)
    ));
    files.delete(&moved, Some(version)).unwrap();
    files.delete(&moved, None).unwrap();
    assert!(files.info(&moved).unwrap().unwrap().deleted);
    files.restore(&moved).unwrap();
    files.report_cursor(EventId(3)).unwrap();
    assert_eq!(files.info(&path("missing.md")).unwrap(), None);

    let events: Vec<_> = files.events(None).unwrap().map(Result::unwrap).collect();
    assert_eq!(events[0], ServerEvent::Ping);
    assert_eq!(events.len(), 6);
}

#[test]
fn files_travel_encrypted() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    exercise(&files);
    files
        .upload(&path("x.md"), b"a sentence nobody else reads", None)
        .unwrap();
    assert!(!setup.server.has_seen("a sentence nobody else reads"));
}

#[test]
fn the_same_works_over_a_real_connection() {
    let server = TestServer::new(Arc::new(SystemClock));
    let socket = server.listen().unwrap();
    let connection = Arc::new(HttpTransport::new("test"));
    let device = connected(&socket.url, connection, Arc::new(SystemClock));
    device
        .register("ada@example.org", &password(PASSWORD), "Ada")
        .unwrap();
    exercise(&new_files(&device));
}

#[test]
fn only_requests_that_change_nothing_are_repeated() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    files.upload(&path("a.md"), b"one", None).unwrap();
    setup.server.set_faults(Faults {
        lose: 1000,
        ..Faults::default()
    });
    setup.server.forget_requests();
    assert!(matches!(files.info(&path("a.md")), Err(Error::Offline(_))));
    assert_eq!(setup.server.requests().len(), 3);
    setup.server.forget_requests();
    let lost = files.upload(&path("a.md"), b"two", None);
    assert!(matches!(lost, Err(Error::Offline(_))));
    assert_eq!(setup.server.requests().len(), 1);
}

#[test]
fn an_answer_that_ends_early_is_not_taken_for_the_whole() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    for name in 0..60 {
        files
            .upload(&path(&format!("{name}.md")), b"text", None)
            .unwrap();
    }
    assert_eq!(files.list().unwrap().files.items.len(), 60);
    setup.server.set_faults(Faults {
        cut: 1000,
        ..Faults::default()
    });
    assert!(files.list().is_err());
    assert!(files.download(&path("1.md"), None).is_err());
    assert!(files.download_many(&[path("1.md")], |_, _| {}).is_err());
    assert!(files.changes(None, 100).is_err());
}
