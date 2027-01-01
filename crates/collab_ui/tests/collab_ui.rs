#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use collab::{Action, LocalNote, Me, Selection, Session, Standing};
use collab_ui::LiveNote;
use gpui::{Entity, TestAppContext};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use sync::{
    Access, AccessLevel, AccessRule, SyncPath, UserId,
    collab::{CloseReason, ServerFrame},
    wire::EncryptionMode,
};
use sync_client::{Client, ClientOptions, DeviceInfo, Room, RoomEvent, SystemClock, VaultFiles};
use sync_test_server::{Socket, TestServer};
use sync_ui::{RemoteChoice, SyncServices, TextSetAside, VaultSync};
use test_window::{TestWindow, vault_path};
use vault::{TrashedContent, Vault};

const EMAIL: &str = "ada@example.org";
const NOTE: &str = "# Plans\n\nBuy milk.\n";

fn until(
    what: &str,
    cx: &mut TestAppContext,
    mut is_done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        thread::sleep(Duration::from_millis(20));
        cx.executor().advance_clock(Duration::from_millis(80));
    }
}

fn password() -> Password {
    Password::new("correct horse battery".to_owned())
}

/// The app with the note open, in a vault that syncs.
struct App {
    window: TestWindow,
    server: TestServer,
    socket: Option<Socket>,
    files: VaultFiles,
    sync: Entity<VaultSync>,
}

impl App {
    fn new(has_rooms: bool, cx: &mut TestAppContext) -> Self {
        let server = TestServer::new(Arc::new(SystemClock));
        let socket = has_rooms.then(|| server.listen().unwrap());
        let address = socket
            .as_ref()
            .map_or("https://sync.invalid", |socket| &socket.url);
        let device = DeviceInfo {
            name: "Test computer".to_owned(),
            kind: "macos".to_owned(),
        };
        let client = |secrets| {
            Client::new(ClientOptions {
                server: address.parse().unwrap(),
                device: device.clone(),
                transport: Arc::new(server.clone()),
                secrets,
                clock: Arc::new(SystemClock),
            })
        };
        let secrets = Arc::new(MemorySecrets::default());
        client(secrets.clone())
            .register(EMAIL, &password(), "Ada Lovelace")
            .unwrap();
        let services = SyncServices {
            official: Some(address.parse().unwrap()),
            plans: None,
            device: device.clone(),
            transport: Arc::new(server.clone()),
            secrets,
            clock: Arc::new(SystemClock),
        };
        let init = |cx: &mut gpui::App| {
            cx.set_global(services);
            history_ui::init(cx).unwrap();
            sync_ui::init(cx).unwrap();
            collab_ui::init(cx).unwrap();
        };
        let window = TestWindow::new(&[("Plan.md", NOTE)], init, cx);
        window.open_note("Plan.md", cx);
        let open = window.vault(cx);
        let sync = cx.update(|cx| VaultSync::of(&open, cx));
        until("the sync settings", cx, |cx| {
            sync.read_with(cx, |sync, _| sync.link().is_some())
        });
        let linked = sync.update(cx, |sync, cx| {
            sync.turn_on(
                RemoteChoice::New {
                    name: "Notes".to_owned(),
                    mode: EncryptionMode::EndToEnd,
                },
                cx,
            )
        });
        cx.spawn(async move |_| linked.await.unwrap()).detach();
        until("the vault on the server", cx, |cx| {
            sync.read_with(cx, |sync, _| sync.files().is_some())
        });
        let id = sync.read_with(cx, |sync, _| sync.files().unwrap().vault().clone());
        let elsewhere = client(Arc::new(MemorySecrets::default()));
        elsewhere.sign_in(EMAIL, &password()).unwrap();
        let key = match elsewhere.vault_key(&id).unwrap() {
            sync_client::VaultKeyAccess::Open(key) => key,
            other => panic!("{other:?}"),
        };
        Self {
            files: VaultFiles::new(elsewhere, id, key),
            window,
            server,
            socket,
            sync,
        }
    }

    fn standing(&self, cx: &mut TestAppContext) -> Standing {
        let document = self.window.document(cx);
        cx.read(|cx| {
            LiveNote::known(&document, cx)
                .unwrap()
                .read(cx)
                .standing(cx)
        })
    }

    /// Takes the server away from this computer, or gives it back.
    fn set_offline(&self, is_offline: bool, cx: &mut TestAppContext) {
        let files = self.sync.read_with(cx, |sync, _| sync.files());
        let device = files.unwrap().client().device_id().unwrap();
        self.server.set_offline(device.as_str(), is_offline);
        if is_offline {
            self.socket.as_ref().unwrap().close_rooms(EMAIL, 1001);
        }
    }

    /// Changes the file on the server, as another computer does.
    fn change(&self, path: &str, edit: impl FnOnce(&str) -> String) {
        let path: SyncPath = path.parse().unwrap();
        let there = self.files.info(&path).unwrap().unwrap();
        let content = self.files.download(&path, None).unwrap();
        let text = edit(str::from_utf8(&content.bytes).unwrap());
        self.files
            .upload(&path, text.as_bytes(), Some(there.version))
            .unwrap();
    }

    fn sent(&self) -> String {
        let path: SyncPath = "Plan.md".parse().unwrap();
        let content = self.files.download(&path, None).unwrap();
        String::from_utf8(content.bytes).unwrap()
    }
}

/// What is in the trash and among the recovered texts.
fn texts_put_aside(vault: &Vault) -> Vec<String> {
    let trash = vault.trash().unwrap().into_iter();
    let trashed = trash.map(|item| match vault.read_trashed(&item.id).unwrap() {
        TrashedContent::File(bytes) => bytes,
        TrashedContent::Folder(files) => panic!("a folder with {files:?}"),
    });
    let recovered = vault.recovered().unwrap().into_iter();
    let recovered = recovered.map(|item| vault.read_recovered(&item.id).unwrap());
    trashed
        .chain(recovered)
        .map(|bytes| String::from_utf8(bytes).unwrap())
        .collect()
}

/// Someone else who has the note open.
struct Other {
    session: Session,
    files: VaultFiles,
    path: &'static str,
    room: Option<Room>,
    said: mpsc::Receiver<RoomEvent>,
}

impl Other {
    fn new(app: &App, name: &str, cx: &TestAppContext) -> Self {
        Self::with_file(app, name, false, cx)
    }

    /// With `keeps_file` the others leave the file to this one, who never writes it.
    fn with_file(app: &App, name: &str, keeps_file: bool, cx: &TestAppContext) -> Self {
        let local = LocalNote {
            text: app.sent(),
            known: app.sent(),
            is_current: true,
        };
        let me = Me {
            id: UserId::new(name),
            name: name.to_owned(),
            avatar_url: None,
            syncs_files: keeps_file,
        };
        Self {
            session: Session::new(local, me, cx.executor().now()),
            files: app.files.clone(),
            path: "Plan.md",
            room: None,
            said: mpsc::channel().1,
        }
    }

    fn turn(&mut self, cx: &TestAppContext) {
        let now = cx.executor().now();
        while let Ok(event) = self.said.try_recv() {
            match event {
                RoomEvent::Message(message) => drop(self.session.receive_message(message, now)),
                RoomEvent::Frame {
                    op,
                    sender,
                    payload,
                } => {
                    let frame = ServerFrame {
                        op,
                        sender: &sender,
                        payload: &payload,
                    };
                    self.session.receive_frame(frame, now);
                }
                RoomEvent::Unreadable => panic!("unreadable"),
                RoomEvent::Closed(reason) => self.session.receive_close(reason, now),
            }
        }
        self.session.advance(now);
        while let Some(action) = self.session.next_action() {
            match action {
                Action::Open => {
                    let (say, said) = mpsc::channel();
                    self.said = said;
                    let hear = move |event| drop(say.send(event));
                    let path = self.path.parse().unwrap();
                    self.room = Some(self.files.join_room(&path, hear).unwrap());
                }
                Action::Send { op, payload } => self.room.as_ref().unwrap().send(op, payload),
                _ => {}
            }
        }
    }

    fn write(&mut self, before: &str, text: &str, cx: &TestAppContext) {
        let place = self.session.text().find(before).unwrap();
        assert!(self.session.edit(place..place, text, cx.executor().now()));
    }
}

#[gpui::test]
fn two_people_write_in_a_note(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    let window = &app.window;
    until("the connection", cx, |cx| {
        app.standing(cx) == Standing::Together
    });
    assert!(!window.shows("person", cx));
    window.listen(cx);
    let mut grace = Other::new(&app, "Grace Hopper", cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        window.shows("person", cx) && grace.session.people().len() == 1
    });

    assert_eq!(window.said(cx), ["Ada Lovelace is in this note"]);

    window.typed("Mine. ", cx);
    grace.write("Buy", "Hers. ", cx);
    let selection = Selection {
        anchor: 9,
        head: 15,
    };
    grace.session.select(Some(selection), cx.executor().now());
    until("both texts", cx, |cx| {
        grace.turn(cx);
        let text = window.text(cx);
        text.contains("Mine. ") && text.contains("Hers. ") && text == grace.session.text()
    });
    until("the cursor", cx, |cx| {
        grace.turn(cx);
        window.shows("other-cursor", cx)
    });
    until("the file on the server", cx, |cx| {
        grace.turn(cx);
        app.sent() == grace.session.text()
    });

    window.keys("ctrl-z", cx);
    until("the undo", cx, |cx| {
        grace.turn(cx);
        !grace.session.text().contains("Mine")
    });
    assert_eq!(window.text(cx), NOTE.replace("Buy", "Hers. Buy"));
    assert_eq!(window.text(cx), grace.session.text());

    let renamed = window.vault(cx).update(cx, |vault, cx| {
        vault.rename(vault_path("Plan.md"), vault_path("New.md"), cx)
    });
    cx.spawn(async move |_| renamed.await.unwrap()).detach();
    until("the new name", cx, |cx| {
        app.standing(cx) == Standing::Connecting
    });
    until("the connection under the new name", cx, |cx| {
        app.standing(cx) == Standing::Together
    });
    let left = "Ada Lovelace left this note";
    until("the words", cx, |cx| {
        window.said(cx).iter().any(|words| words == left)
    });
    grace.path = "New.md";
    grace
        .session
        .receive_close(CloseReason::ServerShutdown, cx.executor().now());
    window.typed("After. ", cx);
    until("the text under the new name", cx, |cx| {
        grace.turn(cx);
        grace.session.text().contains("After. ") && window.shows("person", cx)
    });
}

#[gpui::test]
fn the_file_waits_for_a_connection_that_hangs(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    until("the connection", cx, |cx| {
        app.standing(cx) == Standing::Together
    });
    app.window.typed("First. ", cx);
    until("the file on the server", cx, |_| {
        app.sent().contains("First. ")
    });

    app.socket.as_ref().unwrap().hang_rooms(true);
    app.window.typed("Second. ", cx);
    until("the file", cx, |_| {
        app.window
            .on_disk("Plan.md")
            .is_some_and(|text| text.contains("Second. "))
    });
    let end = Instant::now() + Duration::from_secs(3);
    until("the time for an upload", cx, |_| {
        assert!(!app.sent().contains("Second. "));
        Instant::now() > end
    });
    app.window.write_outside("Other.md", "Other\n", cx);
    let other: SyncPath = "Other.md".parse().unwrap();
    until("another file on the server", cx, |_| {
        app.files.info(&other).unwrap().is_some()
    });
    assert!(!app.sent().contains("Second. "));

    app.socket.as_ref().unwrap().hang_rooms(false);
    until("the rest on the server", cx, |cx| {
        app.sent() == app.window.text(cx)
    });
}

/// The text of the others is not in the file then, so the file waits for the decision of the person.
#[gpui::test]
fn a_file_that_another_program_changed_goes_up_after_the_decision(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    until("the connection", cx, |cx| {
        app.standing(cx) == Standing::Together
    });
    app.window.typed("Mine", cx);
    app.window
        .write_outside("Plan.md", &NOTE.replace("# ", "Theirs "), cx);
    let document = app.window.document(cx);
    until("the question", cx, |cx| {
        document.read_with(cx, |document, _| document.problem().is_some())
    });
    let end = Instant::now() + Duration::from_secs(3);
    until("the time for an upload", cx, |_| {
        assert!(!app.sent().contains("Theirs"));
        Instant::now() > end
    });
    let summary = app.sync.read_with(cx, |sync, _| sync.summary()).unwrap();
    assert!(summary.is_working, "{summary:?}");

    document.update(cx, |document, cx| document.keep_text(cx));
    until("the decision on the server", cx, |cx| {
        app.sent().contains("Mine") && app.sent() == app.window.text(cx)
    });
}

#[gpui::test]
fn texts_from_a_long_time_without_the_server_come_together(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    let window = &app.window;
    let mut grace = Other::new(&app, "Grace Hopper", cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        window.shows("person", cx) && grace.session.people().len() == 1
    });
    window.typed("Mine. ", cx);
    grace.write("Buy", "Hers. ", cx);
    until("both texts", cx, |cx| {
        grace.turn(cx);
        let text = window.text(cx);
        text.contains("Mine. ") && text.contains("Hers. ") && text == grace.session.text()
    });

    app.set_offline(true, cx);
    until("the end of the connection", cx, |cx| {
        app.standing(cx) == Standing::Reconnecting
    });
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
        grace.turn(cx);
    }
    window.typed("Alone. ", cx);
    until("the other connection", cx, |cx| {
        grace.turn(cx);
        grace.session.status() == collab::Status::Live
    });
    grace.write("Buy", "Meanwhile. ", cx);
    assert_eq!(app.standing(cx), Standing::Reconnecting);

    app.set_offline(false, cx);
    until("one text", cx, |cx| {
        grace.turn(cx);
        let text = window.text(cx);
        text == grace.session.text() && text.contains("Alone. ") && text.contains("Meanwhile. ")
    });
    let text = window.text(cx);
    assert_eq!(text.matches("Mine. ").count(), 1, "{text}");
    assert!(!text.contains("<<<<<<<"), "{text}");
    until("the file on the server", cx, |cx| {
        grace.turn(cx);
        app.sent() == grace.session.text()
    });
}

/// The app writes without the server, and everyone else has closed the note.
fn left_alone(cx: &mut TestAppContext) -> App {
    let app = App::new(true, cx);
    let mut grace = Other::new(&app, "Grace Hopper", cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        app.window.shows("person", cx) && grace.session.people().len() == 1
    });
    grace.write("Buy", "Hers. ", cx);
    until("the shared text on the server", cx, |cx| {
        grace.turn(cx);
        app.window.text(cx).contains("Hers. ") && app.sent().contains("Hers. ")
    });
    app.set_offline(true, cx);
    app.window.typed("Alone. ", cx);
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.standing(cx), Standing::Reconnecting);
    app
}

#[gpui::test]
fn a_note_that_the_others_opened_again_takes_what_was_written_alone(cx: &mut TestAppContext) {
    let app = left_alone(cx);
    let mut edsger = Other::new(&app, "Edsger Dijkstra", cx);
    until("the note of the others", cx, |cx| {
        edsger.turn(cx);
        edsger.session.status() == collab::Status::Live
    });
    edsger.write("Buy", "Later. ", cx);
    edsger.turn(cx);

    app.set_offline(false, cx);
    until("one text", cx, |cx| {
        edsger.turn(cx);
        app.window.text(cx) == edsger.session.text()
            && app.sent() == edsger.session.text()
            && ["Hers. ", "Alone. ", "Later. "]
                .iter()
                .all(|part| edsger.session.text().matches(part).count() == 1)
    });
}

#[gpui::test]
fn a_note_that_changed_as_a_file_takes_what_was_written_alone(cx: &mut TestAppContext) {
    let app = left_alone(cx);
    let path: SyncPath = "Plan.md".parse().unwrap();
    let there = app.files.info(&path).unwrap().unwrap();
    let changed = app.sent().replace("milk.\n", "milk.\n\nFrom a file.\n");
    app.files
        .upload(&path, changed.as_bytes(), Some(there.version))
        .unwrap();

    app.set_offline(false, cx);
    until("one text", cx, |cx| {
        let text = app.window.text(cx);
        app.sent() == text
            && ["Hers. ", "Alone. ", "From a file."]
                .iter()
                .all(|part| text.matches(part).count() == 1)
    });
}

/// The app writes without the server, while someone else goes on and closes the note. Returns what the
/// shared text had by then.
fn left_behind(cx: &mut TestAppContext) -> (App, String) {
    let app = App::new(true, cx);
    let mut grace = Other::new(&app, "Grace Hopper", cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        app.window.shows("person", cx) && grace.session.people().len() == 1
    });
    app.set_offline(true, cx);
    app.window.typed("Alone. ", cx);
    until("the other connection", cx, |cx| {
        grace.turn(cx);
        app.standing(cx) == Standing::Reconnecting && grace.session.status() == collab::Status::Live
    });
    grace.write("Buy", "Hers. ", cx);
    until("her words", cx, |cx| {
        grace.turn(cx);
        grace
            .session
            .deadline()
            .is_none_or(|due| due > cx.executor().now())
    });
    (app, grace.session.text().to_owned())
}

fn has_one_text(app: &App, parts: &[&str], cx: &mut TestAppContext) {
    until("one text", cx, |cx| {
        let text = app.window.text(cx);
        app.sent() == text && parts.iter().all(|part| text.matches(part).count() == 1)
    });
    let sync = &app.sync;
    assert!(sync.read_with(cx, |sync, _| sync.conflicts().is_empty()));
}

#[gpui::test]
fn a_change_of_the_file_starts_from_what_everyone_shared(cx: &mut TestAppContext) {
    let (app, shared) = left_behind(cx);
    app.change("Plan.md", |_| shared);
    app.change("Plan.md", |text| text.replace("Hers. Buy", "Hers. Now buy"));

    app.set_offline(false, cx);
    has_one_text(&app, &["Hers. ", "Alone. ", "Now buy"], cx);
}

/// Another program can change the file before the shared text was sent.
#[gpui::test]
fn a_change_of_the_file_is_known_without_the_version_from_before(cx: &mut TestAppContext) {
    let (app, shared) = left_behind(cx);
    app.change("Plan.md", |_| format!("{shared}At the end.\n"));

    app.set_offline(false, cx);
    has_one_text(&app, &["Hers. ", "Alone. ", "At the end."], cx);
}

#[gpui::test]
fn another_note_with_the_same_name_keeps_its_text(cx: &mut TestAppContext) {
    let (app, shared) = left_behind(cx);
    app.change("Plan.md", |_| shared);
    let [old, moved] = ["Plan.md", "Moved.md"].map(|path| path.parse::<SyncPath>().unwrap());
    app.files.rename(&old, &moved, None).unwrap();
    let another = "Something else entirely.\n";
    app.files.upload(&old, another.as_bytes(), None).unwrap();

    app.set_offline(false, cx);
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.sent(), another);
    let contents = app.window.text(cx);
    assert!(contents.contains("Alone. "), "{contents}");
}

#[gpui::test]
fn what_was_written_alone_stays_when_the_others_deleted_the_note(cx: &mut TestAppContext) {
    let app = left_alone(cx);
    let path: SyncPath = "Plan.md".parse().unwrap();
    let there = app.files.info(&path).unwrap().unwrap();
    app.files.delete(&path, Some(there.version)).unwrap();

    app.set_offline(false, cx);
    until("the note on the server", cx, |cx| {
        let there = app.files.info(&path).unwrap();
        there.is_some_and(|there| !there.deleted) && app.sent() == app.window.text(cx)
    });
    assert!(app.window.text(cx).contains("Alone. "));
}

#[gpui::test]
fn a_note_syncs_as_a_file_without_a_connection(cx: &mut TestAppContext) {
    let app = App::new(false, cx);
    until("the failure", cx, |cx| {
        app.standing(cx) == Standing::OutOfReach
    });
    assert!(app.window.shows("live-notice", cx));
    app.window.typed("Mine. ", cx);
    until("the file on the server", cx, |_| {
        app.sent().contains("Mine. ")
    });
    assert!(
        app.sync
            .read_with(cx, |sync, _| sync.conflicts().is_empty())
    );
}

#[gpui::test]
fn a_text_that_is_only_in_the_history_makes_a_notice(cx: &mut TestAppContext) {
    let app = App::new(false, cx);
    app.window.write_outside("Other.md", "Text\n", cx);
    app.window.open_note("Other.md", cx);
    app.sync.update(cx, |_, cx| {
        cx.emit(TextSetAside {
            note: vault_path("Plan.md"),
            text: "Mine".into(),
            is_kept: true,
        })
    });
    cx.run_until_parked();
    app.window.click("toast.action", cx);
    until("the note", cx, |cx| app.window.text(cx) == NOTE);
    until("its history", cx, |cx| app.window.shows("note-history", cx));
}

#[gpui::test]
fn a_text_that_the_history_does_not_take_waits_after_the_note_is_closed(cx: &mut TestAppContext) {
    let app = left_alone(cx);
    let open = app.window.vault(cx);
    let vault = cx.read(|cx| open.read(cx).vault().clone());
    let history = vault.location().join(".pitaya/history");
    fs::remove_dir_all(&history).ok();
    fs::write(&history, "in the way").unwrap();

    let access = Access::Limited {
        base: AccessLevel::View,
        rules: Vec::new(),
    };
    app.server
        .set_access(&app.files.vault().clone(), EMAIL, access);
    app.set_offline(false, cx);
    until("the notice", cx, |cx| {
        app.window.shows("toast.action", cx) && !app.window.text(cx).contains("Alone. ")
    });
    app.window.click("toast.action", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.unwrap().contains("Alone. "));

    app.window.write_outside("Other.md", "Text\n", cx);
    app.window.open_note("Other.md", cx);
    fs::remove_file(&history).unwrap();
    until("the version", cx, |_| {
        let note = vault_path("Plan.md");
        let versions = vault.versions(&note).unwrap();
        let mut texts = versions
            .iter()
            .map(|version| vault.read_version(&note, &version.id).unwrap());
        texts.any(|text| text.contains("Alone. "))
    });
}

#[gpui::test]
fn a_note_that_the_person_may_no_longer_open_leaves_with_all_its_text(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    until("the connection", cx, |cx| {
        app.standing(cx) == Standing::Together
    });
    app.window.typed("Sent. ", cx);
    until("the file on the server", cx, |_| {
        app.sent().contains("Sent. ")
    });
    app.window.typed("Typing ", cx);
    let access = |level| Access::Limited {
        base: AccessLevel::Edit,
        rules: vec![AccessRule {
            path: "Plan.md".to_owned(),
            level,
        }],
    };
    let id = app.files.vault().clone();
    app.server.set_access(&id, EMAIL, access(AccessLevel::None));
    app.socket.as_ref().unwrap().close_rooms(EMAIL, 4403);
    app.window.typed("goes on. ", cx);
    until("the note to leave", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        app.window.on_disk("Plan.md").is_none()
    });
    for _ in 0..120 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.window.on_disk("Plan.md"), None);
    let open = app.window.vault(cx);
    let kept = open.read_with(cx, |open, _| texts_put_aside(open.vault()));
    let whole = "Sent. Typing goes on. # Plans\n\nBuy milk.\n";
    assert!(kept.iter().any(|text| text == whole), "{kept:?}");
    app.server.set_access(&id, EMAIL, access(AccessLevel::Edit));
    assert!(!app.sent().contains("goes on"));
}

/// The app opens the note again, after a change that only its file and the server have. Those who are
/// in the note do not have it yet.
fn opened_again(keeps_file: bool, cx: &mut TestAppContext) -> (App, Other) {
    let app = App::new(true, cx);
    let mut grace = Other::with_file(&app, "Grace Hopper", keeps_file, cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        app.window.shows("person", cx) && grace.session.people().len() == 1
    });
    grace.write("Buy", "Hers. ", cx);
    until("her words", cx, |cx| {
        grace.turn(cx);
        app.window.text(cx).contains("Hers. ")
    });
    app.window.write_outside("Other.md", "Text\n", cx);
    app.window.open_note("Other.md", cx);
    let alone = NOTE
        .replace("Buy", "Hers. Buy")
        .replace("milk.\n", "milk.\n\nAlone.\n");
    until("the app to leave", cx, |cx| {
        grace.turn(cx);
        grace.session.people().is_empty()
    });
    app.window.write_outside("Plan.md", &alone, cx);
    until("the file on the server", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        grace.turn(cx);
        app.sent() == alone
    });
    app.window.open_note("Plan.md", cx);
    until("the two again", cx, |cx| {
        grace.turn(cx);
        grace.session.people().len() == 1
    });
    (app, grace)
}

#[gpui::test]
fn what_was_written_alone_stays_when_the_note_opens_again(cx: &mut TestAppContext) {
    let (app, mut grace) = opened_again(false, cx);
    grace.write("Buy", "Later. ", cx);
    until("one text", cx, |cx| {
        grace.turn(cx);
        app.window.text(cx) == grace.session.text() && grace.session.text().contains("Alone.")
    });
    has_one_text(&app, &["Hers. ", "Alone.", "Later. "], cx);
}

/// The one who keeps the file goes before the words from the file are in the shared text.
#[gpui::test]
fn what_was_written_alone_stays_when_the_keeper_of_the_file_goes(cx: &mut TestAppContext) {
    let (app, mut grace) = opened_again(true, cx);
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(1));
        grace.turn(cx);
    }
    assert!(!app.window.text(cx).contains("Alone."));
    assert!(app.sent().contains("Alone."));
    drop(grace);
    has_one_text(&app, &["Hers. ", "Alone."], cx);
}

/// No file has the last words of someone whose connection breaks.
#[gpui::test]
fn what_someone_wrote_before_they_were_cut_off_stays_when_the_note_opens_again(
    cx: &mut TestAppContext,
) {
    let app = App::new(true, cx);
    let mut grace = Other::with_file(&app, "Grace Hopper", true, cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        app.window.shows("person", cx) && grace.session.people().len() == 1
    });
    app.window.write_outside("Other.md", "Text\n", cx);
    app.window.open_note("Other.md", cx);
    until("the app to leave", cx, |cx| {
        grace.turn(cx);
        grace.session.people().is_empty()
    });
    grace.write("Buy", "Hers. ", cx);
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(50));
        grace.turn(cx);
        thread::sleep(Duration::from_millis(5));
    }
    grace.room = None;
    let now = cx.executor().now();
    grace.session.receive_close(CloseReason::Network, now);

    app.window
        .write_outside("Plan.md", &format!("{NOTE}\nAlone.\n"), cx);
    until("the file on the server", cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        app.sent().contains("Alone.")
    });
    assert!(!app.sent().contains("Hers. "));
    app.window.open_note("Plan.md", cx);
    until("both texts", cx, |cx| {
        app.window.text(cx).contains("Hers. ") && app.window.text(cx).contains("Alone.")
    });
    has_one_text(&app, &["Hers. ", "Alone."], cx);
    until("one text", cx, |cx| {
        grace.turn(cx);
        app.window.text(cx) == grace.session.text()
    });
    has_one_text(&app, &["Hers. ", "Alone."], cx);
}

/// Nobody stops typing for long enough for the note to be saved by itself.
#[gpui::test]
fn a_change_of_the_file_comes_in_while_someone_types(cx: &mut TestAppContext) {
    let app = App::new(true, cx);
    let mut grace = Other::new(&app, "Grace Hopper", cx);
    until("the two", cx, |cx| {
        grace.turn(cx);
        app.window.shows("person", cx) && grace.session.people().len() == 1
    });
    app.window.typed("Typed", cx);
    app.change("Plan.md", |text| format!("{text}\nElsewhere.\n"));
    let mut typed = "Typed".to_owned();
    let end = Instant::now() + Duration::from_secs(20);
    while !app.window.text(cx).contains("Elsewhere.") {
        assert!(Instant::now() < end, "waited too long for the change");
        app.window.typed("x", cx);
        typed.push('x');
        grace.turn(cx);
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
    }
    app.window.typed(" on", cx);
    let text = app.window.text(cx);
    assert!(text.contains(&format!("{typed} on")), "{text}");
    app.window.keys("ctrl-z", cx);
    let text = app.window.text(cx);
    assert!(
        !text.contains(" on") && text.contains("Elsewhere."),
        "{text}"
    );
    has_one_text(&app, &["Elsewhere."], cx);
}
