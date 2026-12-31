use pretty_assertions::assert_eq;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{base64, fixture, opens_only_intact};
use crate::{
    CryptoError, VaultId, VaultKey,
    collab::{
        CollabKey, ControlMessage, FrameOp, Peer, ServerFrame, encode_client_frame,
        encode_compact_message,
    },
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Collab {
    vault_key: String,
    vault_id: VaultId,
    nonce: String,
    envelopes: Vec<Envelope>,
    client_frames: Vec<String>,
    server_frames: Vec<Frame>,
    messages: Vec<Message>,
    compact: String,
}

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    envelope: String,
}

#[derive(Deserialize)]
struct Frame {
    bytes: String,
    frame: Option<ParsedFrame>,
}

#[derive(Deserialize)]
struct ParsedFrame {
    op: u8,
    sender: String,
    payload: String,
}

#[derive(Deserialize)]
struct Message {
    message: Value,
    parsed: Value,
}

#[test]
fn seals_and_opens_envelopes_like_typescript() {
    let collab: Collab = fixture("typescript/collab.json");
    let key = CollabKey::derive(&VaultKey::from_base64(&collab.vault_key).unwrap());
    let nonce: [u8; 12] = base64(&collab.nonce).try_into().unwrap();
    let another_vault = VaultId::new("another vault");

    for Envelope { payload, envelope } in collab.envelopes {
        let (payload, envelope) = (base64(&payload), base64(&envelope));
        assert_eq!(
            key.seal_with_nonce(&collab.vault_id, &payload, nonce),
            envelope
        );
        assert_eq!(
            key.open(&another_vault, &envelope),
            Err(CryptoError::Rejected)
        );
        assert_eq!(
            opens_only_intact(&envelope, |envelope| key.open(&collab.vault_id, envelope)),
            payload
        );
    }
}

#[test]
fn encodes_and_decodes_frames_like_typescript() {
    let collab: Collab = fixture("typescript/collab.json");
    let ops = [
        FrameOp::SyncStep1,
        FrameOp::SyncStep2,
        FrameOp::Update,
        FrameOp::Awareness,
    ];
    let client_frames: Vec<Vec<u8>> = collab.client_frames.iter().map(|f| base64(f)).collect();
    assert_eq!(
        ops.map(|op| encode_client_frame(op, &[9, 8, 7])).to_vec(),
        client_frames
    );
    assert_eq!(encode_compact_message(&[9, 8, 7], 42), collab.compact);

    for Frame { bytes, frame } in collab.server_frames {
        let bytes = base64(&bytes);
        let decoded = ServerFrame::decode(&bytes).ok();
        assert_eq!(
            decoded.map(|frame| (frame.op as u8, frame.sender, frame.payload.to_vec())),
            frame
                .as_ref()
                .map(|frame| (frame.op, frame.sender.as_str(), base64(&frame.payload)))
        );
    }
}

#[test]
fn parses_control_messages_like_typescript() {
    let collab: Collab = fixture("typescript/collab.json");
    for Message { message, parsed } in collab.messages {
        let ours = ControlMessage::parse(&message.to_string()).unwrap();
        assert_eq!(as_typescript(ours), parsed);
    }
}

fn as_typescript(message: ControlMessage) -> Value {
    let peer = |peer: &Peer| {
        json!({
            "clientId": peer.client_id,
            "userId": peer.user_id,
            "displayName": peer.display_name,
            "avatarUrl": peer.avatar_url,
            "canWrite": peer.can_write,
        })
    };
    match message {
        ControlMessage::Welcome {
            client_id,
            me,
            up_to,
            peers,
        } => json!({
            "type": "welcome",
            "welcome": {
                "clientId": client_id.unwrap_or_else(|| me.client_id.clone()),
                "upTo": up_to,
                "self": peer(&me),
                "peers": peers.iter().map(peer).collect::<Vec<_>>(),
            },
        }),
        ControlMessage::Synced => json!({ "type": "synced" }),
        ControlMessage::Ping => json!({ "type": "ping" }),
        ControlMessage::PeerJoined { peer: joined } => {
            json!({ "type": "peer-joined", "peer": peer(&joined) })
        }
        ControlMessage::PeerLeft { client_id } => {
            json!({ "type": "peer-left", "clientId": client_id })
        }
        ControlMessage::Unknown => Value::Null,
    }
}
