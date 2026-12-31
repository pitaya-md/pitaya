use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use collab::{Action, LocalNote, Me, Selection, Session, Status};
use pretty_assertions::assert_eq;
use sync::{
    Access, AccessLevel, SyncPath, UserId, VaultId,
    collab::{CloseReason, ServerFrame},
};
use sync_client::{Room, RoomEvent, SystemClock, VaultFiles};
use sync_test_server::TestServer;

use crate::setup::{EMAIL, PASSWORD, connected, new_files, password};

const NOTE: &str = "# Plans\n\nsecret plan\n";

struct Editor {
    session: Session,
    files: VaultFiles,
    path: SyncPath,
    room: Option<Room>,
    said: mpsc::Receiver<RoomEvent>,
    ends: Vec<CloseReason>,
}

impl Editor {
    fn open(files: &VaultFiles, name: &str, text: &str) -> Self {
        let local = LocalNote {
            text: text.to_owned(),
            known: text.to_owned(),
            is_current: true,
        };
        let me = Me {
            id: UserId::new(name),
            name: name.to_owned(),
            avatar_url: None,
            syncs_files: true,
        };
        Self {
            session: Session::new(local, me, Instant::now()),
            files: files.clone(),
            path: "Plans.md".parse().unwrap(),
            room: None,
            said: mpsc::channel().1,
            ends: Vec::new(),
        }
    }

    fn turn(&mut self) {
        let now = Instant::now();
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
                RoomEvent::Unreadable => self.session.receive_unreadable(),
                RoomEvent::Closed(reason) => {
                    self.ends.push(reason);
                    self.session.receive_close(reason, now);
                }
            }
        }
        self.session.advance(now);
        while let Some(action) = self.session.next_action() {
            match action {
                Action::Open => {
                    let (say, said) = mpsc::channel();
                    self.said = said;
                    let room = self.files.join_room(&self.path, move |event| {
                        drop(say.send(event));
                    });
                    self.room = Some(room.unwrap());
                }
                Action::Send { op, payload } => self.room.as_ref().unwrap().send(op, payload),
                Action::Compact { state, up_to } => {
                    self.room.as_ref().unwrap().compact(state, up_to);
                }
                Action::Close => self.room = None,
                Action::Role(_) | Action::KeepCopy(_) | Action::Adopt(_) | Action::Missed(_) => {}
                Action::Weigh(shared) => {
                    self.session.weigh(&shared, false, now);
                }
                Action::Report(problem) => panic!("{problem}"),
            }
        }
    }

    fn close(mut self) {
        self.session.close();
        self.turn();
    }
}

fn until(editors: &mut [&mut Editor], what: &str, is_done: impl Fn(&[&mut Editor]) -> bool) {
    let start = Instant::now();
    while !is_done(editors) {
        assert!(start.elapsed() < Duration::from_secs(20), "never: {what}");
        editors.iter_mut().for_each(|editor| editor.turn());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn files(server: &TestServer, url: &str) -> VaultFiles {
    let device = connected(url, Arc::new(server.clone()), Arc::new(SystemClock));
    device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
    new_files(&device)
}

#[test]
fn an_answer_of_the_server_says_that_the_others_have_everything_before_it() {
    let server = TestServer::new(Arc::new(SystemClock));
    let socket = server.listen().unwrap();
    let files = files(&server, &socket.url);
    let mut ada = Editor::open(&files, "Ada Lovelace", NOTE);
    let mut bob = Editor::open(&files, "Bob Moore", NOTE);
    until(&mut [&mut ada, &mut bob], "both are there", |editors| {
        editors.iter().all(|it| it.session.people().len() == 1)
    });

    let ask = |editor: &Editor| {
        let (say, said) = mpsc::channel();
        let room = editor.room.as_ref().unwrap();
        room.ask(move || say.send(()).unwrap());
        said
    };
    assert!(ada.session.edit(0..0, "typed\n", Instant::now()));
    ada.session.send_now();
    ada.turn();
    assert_eq!(ask(&ada).recv_timeout(Duration::from_secs(20)), Ok(()));
    until(&mut [&mut bob], "the edit arrives", |editors| {
        editors[0].session.text().starts_with("typed")
    });

    socket.hang_rooms(true);
    let answer = ask(&ada);
    assert!(answer.recv_timeout(Duration::from_millis(300)).is_err());
    socket.hang_rooms(false);
    assert_eq!(answer.recv_timeout(Duration::from_secs(20)), Ok(()));
}

#[test]
fn people_edit_a_note_together_and_the_server_cannot_read_it() {
    let server = TestServer::new(Arc::new(SystemClock));
    let socket = server.listen().unwrap();
    let files = files(&server, &socket.url);
    let mut ada = Editor::open(&files, "Ada Lovelace", NOTE);
    let mut bob = Editor::open(&files, "Bob Moore", NOTE);
    until(&mut [&mut ada, &mut bob], "both are there", |editors| {
        editors.iter().all(|it| it.session.people().len() == 1)
    });

    assert!(ada.session.edit(0..0, "hidden words\n", Instant::now()));
    let selection = Selection { anchor: 0, head: 6 };
    ada.session.select(Some(selection), Instant::now());
    until(&mut [&mut ada, &mut bob], "the edit arrives", |editors| {
        editors[1].session.text().starts_with("hidden words")
            && editors[1].session.people()[0].selection == Some(selection)
    });

    socket.forget_changes();
    assert!(bob.session.edit(0..0, "nearly lost, ", Instant::now()));
    until(&mut [&mut ada, &mut bob], "the edit goes back", |editors| {
        editors[0].session.text().starts_with("nearly lost")
    });
    let mut eve = Editor::open(&files, "Eve Holt", NOTE);
    until(
        &mut [&mut ada, &mut bob, &mut eve],
        "someone new gets what the server lost",
        |editors| editors[2].session.text() == editors[0].session.text(),
    );

    socket.close_rooms(EMAIL, 4403);
    until(
        &mut [&mut ada, &mut bob, &mut eve],
        "they come back",
        |editors| {
            editors
                .iter()
                .all(|it| it.ends == [CloseReason::AccessChanged] && it.session.people().len() == 2)
        },
    );
    ada.close();
    until(&mut [&mut bob, &mut eve], "one leaves", |editors| {
        editors.iter().all(|it| it.session.people().len() == 1)
    });
    for text in [
        "secret plan",
        "hidden words",
        "nearly lost",
        "Lovelace",
        "cursor",
    ] {
        assert!(!server.has_seen(text), "{text}");
    }
}

#[test]
fn a_room_says_why_it_does_not_open() {
    let server = TestServer::new(Arc::new(SystemClock));
    let socket = server.listen().unwrap();
    let files = files(&server, &socket.url);
    let vault = VaultId::new("vault");
    let nothing = Access::Limited {
        base: AccessLevel::None,
        rules: Vec::new(),
    };
    server.set_access(&vault, EMAIL, nothing);
    let mut ada = Editor::open(&files, "Ada", NOTE);
    until(&mut [&mut ada], "no access", |editors| {
        editors[0].session.status() == Status::Unavailable(CloseReason::Forbidden)
    });
    assert_eq!(ada.ends, [CloseReason::Forbidden]);

    server.revoke_sessions();
    let mut ada = Editor::open(&files, "Ada", NOTE);
    until(&mut [&mut ada], "signed out", |editors| {
        editors[0].session.status() == Status::Unavailable(CloseReason::Unauthorized)
    });

    let nowhere = connected(
        "http://127.0.0.1:9",
        Arc::new(server.clone()),
        Arc::new(SystemClock),
    );
    nowhere.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    server.set_access(&vault, EMAIL, Access::Full);
    let sync_client::VaultKeyAccess::Open(key) = nowhere.vault_key(&vault).unwrap() else {
        panic!("the vault has a key")
    };
    let mut ada = Editor::open(&VaultFiles::new(nowhere, vault, key), "Ada", NOTE);
    until(&mut [&mut ada], "offline", |editors| {
        editors[0].session.status() == Status::Offline(CloseReason::Network)
    });
    assert_eq!(ada.session.text(), NOTE);
}
