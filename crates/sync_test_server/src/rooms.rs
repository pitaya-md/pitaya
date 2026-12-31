//! People who edit a note together. The server keeps and passes on what it cannot read.

use std::{
    collections::HashMap,
    io,
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use base64ct::{Base64, Encoding};
use parking_lot::Mutex;
use serde_json::{Value, json};
use sync::SyncPath;
use tungstenite::{
    Error, Message, WebSocket, handshake::derive_accept_key, protocol::CloseFrame, protocol::Role,
};

use crate::{
    Answer, Asked, TestServer,
    state::{Caller, State},
};

/// How often a connection looks for something to send.
const TURN: Duration = Duration::from_millis(2);
const SYNC_STEP_1: u8 = 1;
const SYNC_STEP_2: u8 = 2;
const UPDATE: u8 = 3;

#[derive(Clone)]
pub(crate) struct Ticket {
    vault: String,
    path: String,
    email: String,
}

/// The rooms of one server, one for each note.
#[derive(Clone, Default)]
pub(crate) struct Rooms {
    notes: Arc<Mutex<HashMap<(String, String), Room>>>,
    /// How many connections a person can have.
    limit: Arc<Mutex<Option<usize>>>,
    hangs: Arc<AtomicBool>,
}

#[derive(Default)]
struct Room {
    compacted: Option<Vec<u8>>,
    updates: Vec<(u64, Vec<u8>)>,
    members: Vec<Member>,
    is_forgetful: bool,
    number: u64,
}

struct Member {
    peer: Value,
    email: String,
    outbox: mpsc::Sender<Message>,
}

impl Member {
    fn id(&self) -> &str {
        self.peer["client_id"].as_str().unwrap_or_default()
    }
}

impl State {
    pub fn create_ticket(&mut self, asked: &Asked, vault: &str, caller: &Caller) -> Answer {
        let path = asked.body()["file_path"].as_str().map(str::to_owned);
        let member = self
            .vaults
            .get(vault)
            .and_then(|vault| vault.members.get(&caller.email));
        let Some((path, member)) = path.zip(member) else {
            return Answer::error(403, "vault_access_denied");
        };
        let can_read = path
            .parse::<SyncPath>()
            .is_ok_and(|path| member.access.can_read(&path));
        if !can_read {
            return Answer::error(403, "insufficient_role");
        }
        let ticket = format!("ticket-{}", self.number());
        let known = Ticket {
            vault: vault.to_owned(),
            path,
            email: caller.email.clone(),
        };
        self.tickets.insert(ticket.clone(), known);
        Answer::json(&json!({ "ticket": ticket, "expires_at": "2099-01-01T00:00:00Z" }))
    }
}

impl Rooms {
    /// Loses what is sent in all rooms from now on, although the others there still get it.
    pub fn forget_changes(&self) {
        for room in self.notes.lock().values_mut() {
            room.is_forgetful = true;
        }
    }

    pub fn hang(&self, hangs: bool) {
        self.hangs.store(hangs, Ordering::Relaxed);
    }

    pub fn limit(&self, connections: usize) {
        *self.limit.lock() = Some(connections);
    }

    fn is_full_for(&self, email: &str) -> bool {
        let notes = self.notes.lock();
        let members = notes.values().flat_map(|room| &room.members);
        let used = members.filter(|member| member.email == email).count();
        self.limit.lock().is_some_and(|limit| used >= limit)
    }

    /// Closes the connections of a person, as when their access changes.
    pub fn close(&self, email: &str, code: u16) {
        for room in self.notes.lock().values_mut() {
            for member in room.members.iter().filter(|member| member.email == email) {
                let frame = CloseFrame {
                    code: code.into(),
                    reason: "".into(),
                };
                drop(member.outbox.send(Message::Close(Some(frame))));
            }
        }
    }

    /// Answers the request for a connection, and stays until it ends.
    pub fn serve(
        &self,
        server: &TestServer,
        query: &HashMap<String, String>,
        key: &str,
        stream: &TcpStream,
    ) -> io::Result<()> {
        use io::Write;
        let mut stream = stream;
        let ticket = query.get("ticket").map_or("", String::as_str);
        let ticket = server.0.lock().tickets.shift_remove(ticket);
        let path = query.get("path");
        let Some(ticket) = ticket.filter(|ticket| Some(&ticket.path) == path) else {
            return stream.write_all(b"HTTP/1.1 401 Answer\r\nContent-Length: 0\r\n\r\n");
        };
        if self.is_full_for(&ticket.email) {
            return stream.write_all(b"HTTP/1.1 429 Answer\r\nContent-Length: 0\r\n\r\n");
        }
        let accepted = derive_accept_key(key.as_bytes());
        stream.write_all(
            format!(
                "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\n\
                 Upgrade: websocket\r\nSec-WebSocket-Accept: {accepted}\r\n\r\n"
            )
            .as_bytes(),
        )?;
        stream.set_read_timeout(Some(TURN))?;
        let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);
        let (id, inbox) = self.enter(server, &ticket);
        let result = self.talk(server, &ticket, &id, &inbox, &mut socket);
        self.leave(&ticket, &id);
        result
    }

    fn enter(&self, server: &TestServer, ticket: &Ticket) -> (String, mpsc::Receiver<Message>) {
        let (outbox, inbox) = mpsc::channel();
        let mut state = server.0.lock();
        let id = format!("connection-{}", state.number());
        let account = state.accounts.get(&ticket.email);
        let (user, name) = account.map_or_else(Default::default, |account| {
            (account.user_id.clone(), account.display_name.clone())
        });
        let path: Option<SyncPath> = ticket.path.parse().ok();
        let member = state.vaults.get(&ticket.vault);
        let member = member.and_then(|vault| vault.members.get(&ticket.email));
        let can_write = member
            .zip(path)
            .is_some_and(|(member, path)| member.access.can_write(&path));
        drop(state);

        let peer = json!({
            "client_id": id, "user_id": user, "display_name": name, "can_write": can_write,
        });
        let mut rooms = self.notes.lock();
        let room = rooms.entry(ticket.room()).or_default();
        let peers: Vec<_> = room.members.iter().map(|member| &member.peer).collect();
        let up_to = room.updates.last().map_or(0, |(number, _)| *number);
        let mut first = vec![Message::text(
            json!({
                "type": "welcome", "v": 1, "client_id": id, "up_to": up_to,
                "from": peer, "peers": peers,
            })
            .to_string(),
        )];
        first.extend((room.compacted.iter()).map(|state| frame(SYNC_STEP_2, "", state)));
        first.extend((room.updates.iter()).map(|(_, update)| frame(UPDATE, "", update)));
        first.push(Message::text(r#"{"type":"synced"}"#));
        for message in first {
            drop(outbox.send(message));
        }
        room.tell(
            &id,
            &control(&json!({ "type": "peer_joined", "peer": peer })),
        );
        room.members.push(Member {
            peer,
            email: ticket.email.clone(),
            outbox,
        });
        (id, inbox)
    }

    fn leave(&self, ticket: &Ticket, id: &str) {
        if let Some(room) = self.notes.lock().get_mut(&ticket.room()) {
            room.members.retain(|member| member.id() != id);
            room.tell(
                id,
                &control(&json!({ "type": "peer_left", "client_id": id })),
            );
        }
    }

    fn talk(
        &self,
        server: &TestServer,
        ticket: &Ticket,
        id: &str,
        inbox: &mpsc::Receiver<Message>,
        socket: &mut WebSocket<&TcpStream>,
    ) -> io::Result<()> {
        loop {
            if self.hangs.load(Ordering::Relaxed) {
                thread::sleep(TURN);
                continue;
            }
            while let Ok(message) = inbox.try_recv() {
                let is_end = matches!(message, Message::Close(_));
                socket.send(message).map_err(io::Error::other)?;
                if is_end {
                    thread::sleep(TURN);
                    return Ok(());
                }
            }
            let message = match socket.read() {
                Ok(message) => message,
                Err(Error::Io(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(_) => return Ok(()),
            };
            let bytes = message.clone().into_data();
            server.0.lock().room_bytes.extend_from_slice(&bytes);
            if let Some(room) = self.notes.lock().get_mut(&ticket.room()) {
                room.take(id, &message, &bytes);
            }
        }
    }
}

impl Ticket {
    fn room(&self) -> (String, String) {
        (self.vault.clone(), self.path.clone())
    }
}

impl Room {
    fn take(&mut self, id: &str, message: &Message, bytes: &[u8]) {
        let sender = self.members.iter().find(|member| member.id() == id);
        let can_write = sender.is_some_and(|member| member.peer["can_write"] == true);
        match (message, bytes) {
            (Message::Binary(_), [op, payload @ ..]) => {
                if matches!(*op, UPDATE | SYNC_STEP_2) {
                    if !can_write {
                        return;
                    }
                    if !self.is_forgetful {
                        self.number += 1;
                        self.updates.push((self.number, payload.to_vec()));
                    }
                }
                debug_assert!(*op >= SYNC_STEP_1);
                self.tell(id, &frame(*op, id, payload));
            }
            (Message::Text(text), _) if can_write => {
                let asked: Value = serde_json::from_str(text).unwrap_or_default();
                let state = asked["data"].as_str().map(Base64::decode_vec);
                if let (Some(Ok(state)), Some(up_to)) = (state, asked["up_to"].as_u64())
                    && up_to > 0
                {
                    self.compacted = Some(state);
                    self.updates.retain(|(number, _)| *number > up_to);
                }
            }
            _ => {}
        }
    }

    fn tell(&self, from: &str, message: &Message) {
        for member in self.members.iter().filter(|member| member.id() != from) {
            drop(member.outbox.send(message.clone()));
        }
    }
}

fn control(message: &Value) -> Message {
    Message::text(message.to_string())
}

fn frame(op: u8, sender: &str, payload: &[u8]) -> Message {
    let length = u8::try_from(sender.len()).unwrap_or_default();
    let mut bytes = vec![op, length];
    bytes.extend_from_slice(sender.as_bytes());
    bytes.extend_from_slice(payload);
    Message::binary(bytes)
}
