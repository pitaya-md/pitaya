//! Writes `fixtures/sync/rust-live.json`, which the TypeScript tests read.

use std::{error::Error, fs, path::Path, time::Instant};

use base64ct::{Base64, Encoding};
use collab::{Action, LocalNote, Me, Selection, Session};
use serde_json::json;
use sync::{
    UserId,
    collab::{ControlMessage, FrameOp, Peer},
};

fn main() -> Result<(), Box<dyn Error>> {
    let now = Instant::now();
    let user = UserId::new("user-1");
    let me = Me {
        id: user.clone(),
        name: "Ana".to_owned(),
        avatar_url: None,
        syncs_files: true,
    };
    let start = "---\ntags: [a]\n---\n# Nota 🔋\n\nconteúdo\n";
    let mut session = Session::new(
        LocalNote {
            text: start.to_owned(),
            known: start.to_owned(),
            is_current: true,
        },
        me,
        now,
    );
    let peer = Peer {
        client_id: "client-1".to_owned(),
        user_id: Some(user),
        display_name: "Ana".to_owned(),
        avatar_url: None,
        can_write: true,
    };
    session.receive_message(
        ControlMessage::Welcome {
            client_id: None,
            me: peer,
            up_to: 0,
            peers: Vec::new(),
        },
        now,
    );
    session.receive_message(ControlMessage::Synced, now);
    for (from, to) in [("Nota", "ção 🔋🔋"), ("[a]", "[a, b]"), ("🔋\n", "\n")] {
        let place = session.text().find(from).ok_or("the text is not there")?;
        assert!(session.edit(place..place + from.len(), to, now));
    }
    let anchor = session.text().find("conteúdo").ok_or("no such text")?;
    let head = session.text().len();
    session.select(Some(Selection { anchor, head }), now);
    let text = session.text().to_owned();
    session.advance(session.deadline().ok_or("nothing is due")?);
    session.advance(session.deadline().ok_or("nothing is due")?);

    let (mut updates, mut presence) = (Vec::new(), None);
    while let Some(action) = session.next_action() {
        if let Action::Send { op, payload } = action {
            let payload = Base64::encode_string(&payload);
            match op {
                FrameOp::Update => updates.push(payload),
                FrameOp::Awareness => presence = Some(payload),
                FrameOp::SyncStep1 | FrameOp::SyncStep2 => {}
            }
        }
    }
    let units = |place: usize| text[..place].encode_utf16().count();
    let body = units(text.find('#').ok_or("no body")?);
    let fixture = json!({
        "text": text,
        "updates": updates,
        "presence": presence,
        "anchorInBody": units(anchor) - body,
        "headInBody": units(head) - body,
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sync/rust-live.json");
    let mut json = serde_json::to_string_pretty(&fixture)?;
    json.push('\n');
    fs::write(path, json)?;
    Ok(())
}
