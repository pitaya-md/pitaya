use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use base64ct::{Base64, Encoding};
use collab::{Action, Selection, Session};
use pretty_assertions::assert_eq;
use serde::Deserialize;
use sync::{
    UserId,
    collab::{ControlMessage, FrameOp, Peer, ServerFrame},
};

use crate::room::{me, settled};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Live {
    seeds: Vec<Seed>,
    updates: Vec<String>,
    text: String,
    presence: String,
    selected: String,
}

#[derive(Deserialize)]
struct Seed {
    text: String,
    update: String,
}

pub fn peer(id: &str) -> Peer {
    Peer {
        client_id: id.to_owned(),
        user_id: Some(UserId::new(id)),
        display_name: id.to_owned(),
        avatar_url: None,
        can_write: true,
    }
}

pub fn welcomed(text: &str, peers: Vec<Peer>) -> Session {
    let now = Instant::now();
    let mut session = Session::new(settled(text), me("ada"), now);
    let welcome = ControlMessage::Welcome {
        client_id: None,
        me: peer("own"),
        up_to: 0,
        peers,
    };
    session.receive_message(welcome, now);
    session
}

fn live() -> Live {
    let path = "../../fixtures/sync/typescript/live.json";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn last_said(session: &mut Session) -> Vec<u8> {
    let actions = std::iter::from_fn(|| session.next_action());
    let said = actions.filter_map(|action| match action {
        Action::Send { payload, .. } => Some(payload),
        _ => None,
    });
    said.last().unwrap()
}

#[test]
fn a_new_note_starts_as_in_the_other_apps() {
    for Seed { text, update } in live().seeds {
        let mut session = welcomed(&text, Vec::new());
        let message = ControlMessage::Synced;
        session.receive_message(message, Instant::now());
        let sent = std::iter::from_fn(|| session.next_action()).find_map(|action| match action {
            Action::Send {
                op: FrameOp::Update,
                payload,
            } => Some(Base64::encode_string(&payload)),
            _ => None,
        });
        assert_eq!(sent.as_deref(), Some(&*update), "{text:?}");
    }
}

#[test]
fn reads_the_changes_and_the_cursor_of_the_other_apps() {
    let live = live();
    let now = Instant::now();
    let mut session = welcomed("", vec![peer("other")]);
    let mut receive = |op, payload: &str| {
        let payload = Base64::decode_vec(payload).unwrap();
        let frame = ServerFrame {
            op,
            sender: "other",
            payload: &payload,
        };
        session.receive_frame(frame, now);
    };
    for update in &live.updates {
        receive(FrameOp::Update, update);
    }
    receive(FrameOp::Awareness, &live.presence);
    session.receive_message(ControlMessage::Synced, now);
    assert_eq!(session.text(), live.text);
    let anchor = live.text.find(&live.selected).unwrap();
    let head = anchor + live.selected.len();
    let person = &session.people()[0];
    assert_eq!(person.selection, Some(Selection { anchor, head }));
}

#[test]
fn someone_cannot_use_up_the_numbers_of_this_computer() {
    let now = Instant::now();
    let mut session = welcomed("", vec![peer("other")]);
    session.receive_message(ControlMessage::Synced, now);
    let own = last_said(&mut session);
    let client = 1 + own[1..].iter().position(|byte| byte & 0x80 == 0).unwrap();
    let mut gone = own[..=client].to_vec();
    gone.extend([0xff, 0xff, 0xff, 0xff, 0x0f, 4]);
    gone.extend(b"null");
    let frame = ServerFrame {
        op: FrameOp::Awareness,
        sender: "other",
        payload: &gone,
    };
    session.receive_frame(frame, now);
    session.advance(now + Duration::from_secs(1));
    let payload = last_said(&mut session);
    assert_ne!(
        payload[..=client],
        own[..=client],
        "it goes on with another name"
    );
}
