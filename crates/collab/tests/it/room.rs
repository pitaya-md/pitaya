use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use collab::{Action, Edit, FileRole, LocalNote, Me, Session, Status};
use sync::{
    UserId,
    collab::{CloseReason, ControlMessage, FrameOp, Peer, ServerFrame},
};

pub enum Message {
    Control(ControlMessage),
    Frame(FrameOp, String, Vec<u8>),
}

/// One computer, with an editor that only knows what the session tells it.
pub struct Computer {
    pub session: Session,
    pub editor: String,
    pub copies: Vec<String>,
    pub missed: Vec<BTreeMap<String, usize>>,
    pub role: Option<FileRole>,
    name: String,
    pub can_write: bool,
    pub reports: usize,
    connection: Option<String>,
    inbox: VecDeque<Message>,
}

/// A server with one note, which keeps and passes on what it gets as the real one does.
pub struct Room {
    pub now: Instant,
    pub computers: BTreeMap<usize, Computer>,
    pub is_reachable: bool,
    compacted: Option<Vec<u8>>,
    stored: Vec<(u64, Vec<u8>)>,
    ids: u64,
    /// The texts that the file had on the server.
    sent: Vec<String>,
}

pub fn me(name: &str) -> Me {
    Me {
        id: UserId::new(name),
        name: name.to_owned(),
        avatar_url: None,
        syncs_files: true,
    }
}

/// A note that is the same on the server.
pub fn settled(text: &str) -> LocalNote {
    LocalNote {
        text: text.to_owned(),
        known: text.to_owned(),
        is_current: true,
    }
}

impl Room {
    pub fn new() -> Self {
        Self {
            now: Instant::now(),
            computers: BTreeMap::new(),
            is_reachable: true,
            compacted: None,
            stored: Vec::new(),
            ids: 0,
            sent: Vec::new(),
        }
    }

    pub fn join(&mut self, number: usize, text: &str, can_write: bool) {
        self.join_with(number, settled(text), can_write);
    }

    pub fn join_with(&mut self, number: usize, local: LocalNote, can_write: bool) {
        let name = format!("person {number}");
        let computer = Computer {
            editor: local.text.clone(),
            session: Session::new(local, me(&name), self.now),
            copies: Vec::new(),
            missed: Vec::new(),
            role: None,
            name,
            can_write,
            reports: 0,
            connection: None,
            inbox: VecDeque::new(),
        };
        self.computers.insert(number, computer);
    }

    /// Forgets the note, as when someone deletes its file.
    pub fn make_another(&mut self) {
        self.compacted = None;
        self.stored.clear();
    }

    pub fn leave(&mut self, number: usize) {
        let text = self.at(number).session.text().to_owned();
        self.sent.push(text);
        self.at(number).session.close();
        self.act(number);
        self.computers.remove(&number);
    }

    pub fn crash(&mut self, number: usize) {
        self.disconnect(number);
        self.computers.remove(&number);
    }

    pub fn at(&mut self, number: usize) -> &mut Computer {
        self.computers.get_mut(&number).unwrap()
    }

    pub fn write(&mut self, number: usize, range: std::ops::Range<usize>, text: &str) {
        let now = self.now;
        let computer = self.at(number);
        computer.editor.replace_range(range.clone(), text);
        assert!(computer.session.edit(range, text, now));
        assert_eq!(computer.editor, computer.session.text());
    }

    /// Does what this computer asks for.
    pub fn act(&mut self, number: usize) {
        while let Some(action) = self.at(number).session.next_action() {
            match action {
                Action::Open if self.is_reachable => self.connect(number),
                Action::Open => {
                    let now = self.now;
                    let session = &mut self.at(number).session;
                    session.receive_close(CloseReason::Network, now);
                }
                Action::Send { op, payload } => self.relay(number, op, payload),
                Action::Compact { state, up_to } if up_to > 0 => {
                    self.compacted = Some(state);
                    self.stored.retain(|(id, _)| *id > up_to);
                }
                Action::Compact { .. } => {}
                Action::Close => self.disconnect(number),
                Action::Role(role) => self.at(number).role = role,
                Action::KeepCopy(text) => self.at(number).copies.push(text),
                Action::Adopt(_) => {}
                Action::Missed(text) => self.at(number).missed.push(text),
                Action::Weigh(shared) => {
                    let is_file_newer = self.sent.contains(&shared);
                    let now = self.now;
                    let computer = self.at(number);
                    let edits = computer.session.weigh(&shared, is_file_newer, now);
                    computer.apply(&edits);
                }
                Action::Report(_) => self.at(number).reports += 1,
            }
        }
    }

    fn connect(&mut self, number: usize) {
        self.ids += 1;
        let id = format!("connection-{}", self.ids);
        let peers: Vec<_> = self.computers.values().filter_map(Computer::peer).collect();
        let up_to = self.stored.last().map_or(0, |(id, _)| *id);
        let state = self.compacted.iter();
        let state: Vec<_> = state
            .map(|state| (FrameOp::SyncStep2, state.clone()))
            .chain(
                self.stored
                    .iter()
                    .map(|(_, update)| (FrameOp::Update, update.clone())),
            )
            .collect();
        let computer = self.at(number);
        computer.connection = Some(id.clone());
        computer.inbox.clear();
        let peer = computer.peer().unwrap();
        computer
            .inbox
            .push_back(Message::Control(ControlMessage::Welcome {
                client_id: Some(id),
                me: peer.clone(),
                up_to,
                peers,
            }));
        for (op, payload) in state {
            let frame = Message::Frame(op, String::new(), payload);
            computer.inbox.push_back(frame);
        }
        computer
            .inbox
            .push_back(Message::Control(ControlMessage::Synced));
        self.tell_others(number, || {
            Message::Control(ControlMessage::PeerJoined { peer: peer.clone() })
        });
    }

    fn relay(&mut self, number: usize, op: FrameOp, payload: Vec<u8>) {
        let computer = self.at(number);
        let Some(sender) = computer.connection.clone() else {
            return;
        };
        if matches!(op, FrameOp::Update | FrameOp::SyncStep2) {
            assert!(computer.can_write, "a reader may not send changes");
            self.ids += 1;
            self.stored.push((self.ids, payload.clone()));
        }
        self.tell_others(number, || {
            Message::Frame(op, sender.clone(), payload.clone())
        });
    }

    fn tell_others(&mut self, number: usize, message: impl Fn() -> Message) {
        for (other, computer) in &mut self.computers {
            if *other != number && computer.connection.is_some() {
                computer.inbox.push_back(message());
            }
        }
    }

    pub fn disconnect(&mut self, number: usize) {
        let computer = self.at(number);
        computer.inbox.clear();
        if let Some(client_id) = computer.connection.take() {
            self.tell_others(number, || {
                Message::Control(ControlMessage::PeerLeft {
                    client_id: client_id.clone(),
                })
            });
        }
    }

    /// Puts something on the server that no computer can read.
    pub fn store_garbage(&mut self) {
        self.ids += 1;
        self.stored.push((self.ids, vec![0xff; 7]));
    }

    pub fn cut(&mut self, number: usize) {
        self.disconnect(number);
        let now = self.now;
        self.at(number)
            .session
            .receive_close(CloseReason::Network, now);
    }

    /// Delivers one message, and returns whether there was one.
    pub fn deliver(&mut self, number: usize) -> bool {
        self.act(number);
        let now = self.now;
        let computer = self.at(number);
        let Some(message) = computer.inbox.pop_front() else {
            return false;
        };
        let edits = match message {
            Message::Control(message) => computer.session.receive_message(message, now),
            Message::Frame(op, sender, payload) => {
                let frame = ServerFrame {
                    op,
                    sender: &sender,
                    payload: &payload,
                };
                computer.session.receive_frame(frame, now)
            }
        };
        computer.apply(&edits);
        assert_eq!(computer.editor, computer.session.text());
        self.act(number);
        true
    }

    pub fn wait(&mut self, time: Duration) {
        self.now += time;
        let now = self.now;
        for number in self.numbers() {
            self.at(number).session.advance(now);
            self.act(number);
        }
    }

    fn deliver_to_all(&mut self) -> bool {
        let mut is_any = false;
        for number in self.numbers() {
            is_any |= self.deliver(number);
        }
        is_any
    }

    /// Lets everything arrive, without more than a second passing by.
    pub fn settle(&mut self) {
        for _ in 0..10 {
            while self.deliver_to_all() {}
            self.wait(Duration::from_millis(100));
        }
    }

    pub fn numbers(&self) -> Vec<usize> {
        self.computers.keys().copied().collect()
    }

    pub fn leaders(&self) -> Vec<usize> {
        let leads = |(number, computer): (&usize, &Computer)| {
            (computer.role == Some(FileRole::Leader)).then_some(*number)
        };
        self.computers.iter().filter_map(leads).collect()
    }
}

impl Computer {
    fn peer(&self) -> Option<Peer> {
        Some(Peer {
            client_id: self.connection.clone()?,
            user_id: Some(UserId::new(self.name.as_str())),
            display_name: self.name.clone(),
            avatar_url: None,
            can_write: self.can_write,
        })
    }

    fn apply(&mut self, edits: &[Edit]) {
        for edit in edits.iter().rev() {
            self.editor.replace_range(edit.range.clone(), &edit.text);
        }
    }

    pub fn is_live(&self) -> bool {
        self.session.status() == Status::Live
    }
}
