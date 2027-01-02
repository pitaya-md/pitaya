use language::tr;
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use rustls::{
    ClientConfig, ClientConnection,
    pki_types::{IpAddr, ServerName},
};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::{Deserialize, Serialize};
use sync::{
    SyncPath, VaultId,
    collab::{
        CloseReason, CollabKey, ControlMessage, FrameOp, MAX_FRAME_BYTES, ServerFrame,
        encode_client_frame, encode_compact_message,
    },
};
use tungstenite::{
    Error as SocketError, HandshakeError, Message, WebSocket,
    protocol::{WebSocketConfig, frame::coding::CloseCode},
};
use url::{Host, Url};

use crate::{
    Error, Method, Result, VaultFiles,
    client::{Call, parse_json, with_query},
};
use secrets::Secret;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// How often this end asks whether the server is still there. A connection can end without a word.
const ASK_EVERY: Duration = Duration::from_secs(10);
/// The server answers and says something of its own, so a longer silence is a lost connection. A slow
/// one that still moves is not silent.
const SILENCE: Duration = Duration::from_secs(35);
const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const READ_BYTES: usize = 16 * 1024;

/// What the others in a note say. After [`RoomEvent::Closed`] nothing comes any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomEvent {
    Message(ControlMessage),
    Frame {
        op: FrameOp,
        /// The connection it came from. Empty for what the server had.
        sender: String,
        payload: Vec<u8>,
    },
    /// The key of the vault does not open something that arrived.
    Unreadable,
    Closed(CloseReason),
}

/// A connection to the others who have a note open. It ends when this is dropped, after what was
/// sent before is on its way. Nothing here blocks.
///
/// The server sees who is connected to which note, and how much they send. The text, names and
/// cursors leave this computer encrypted.
pub struct Room {
    outbox: mpsc::Sender<Outgoing>,
}

/// Runs once the server has everything that was sent before.
type OnReached = Box<dyn FnOnce() + Send>;

/// The questions that the server did not answer yet, each with its number.
type Asked = Arc<Mutex<VecDeque<(u64, OnReached)>>>;

enum Outgoing {
    Ask(OnReached),
    Frame(FrameOp, Vec<u8>),
    Compact { state: Vec<u8>, up_to: u64 },
}

impl Room {
    pub fn send(&self, op: FrameOp, payload: Vec<u8>) {
        self.push(Outgoing::Frame(op, payload));
    }

    /// Asks the server to keep this one state in the place of all updates up to `up_to`.
    pub fn compact(&self, state: Vec<u8>, up_to: u64) {
        self.push(Outgoing::Compact { state, up_to });
    }

    /// Runs `on_reached` once the server took everything that was sent before. The others may not have
    /// read it yet, but whoever loses the connection before that gets it when they come back. When this
    /// connection ends first, `on_reached` is dropped.
    pub fn ask(&self, on_reached: impl FnOnce() + Send + 'static) {
        self.push(Outgoing::Ask(Box::new(on_reached)));
    }

    fn push(&self, message: Outgoing) {
        if self.outbox.send(message).is_err() {
            log::debug!("the connection to a note ended before something was sent");
        }
    }
}

struct Seal {
    key: CollabKey,
    vault: VaultId,
}

type Socket = Arc<Mutex<WebSocket<Wire>>>;

impl VaultFiles {
    /// Connects to the others who have the note open. `receive` runs on a thread of the room, and
    /// also hears when there is no connection.
    pub fn join_room(
        &self,
        note: &SyncPath,
        receive: impl FnMut(RoomEvent) + Send + 'static,
    ) -> io::Result<Room> {
        let (outbox, outgoing) = mpsc::channel();
        let (files, note) = (self.clone(), note.clone());
        thread::Builder::new()
            .name("note room".to_owned())
            .spawn(move || files.stay_in_room(&note, outgoing, receive))?;
        Ok(Room { outbox })
    }

    fn stay_in_room(
        &self,
        note: &SyncPath,
        outgoing: mpsc::Receiver<Outgoing>,
        mut receive: impl FnMut(RoomEvent),
    ) {
        let reason = self
            .connect(note)
            .and_then(|(socket, tcp)| self.talk(socket, tcp, outgoing, &mut receive))
            .unwrap_or_else(|reason| reason);
        receive(RoomEvent::Closed(reason));
    }

    fn connect(&self, note: &SyncPath) -> Result<(WebSocket<Wire>, TcpStream), CloseReason> {
        let ticket = self.room_ticket(note).map_err(|error| {
            log::debug!("the server gives no ticket for a note: {error}");
            match error {
                Error::SignedOut => CloseReason::Unauthorized,
                Error::PlanLimit(_) => CloseReason::Subscription,
                Error::NoAccess(_) => CloseReason::Forbidden,
                _ => CloseReason::Network,
            }
        })?;
        let path = with_query(
            &self.path("/collab"),
            [
                ("path", Some(note.to_string())),
                ("ticket", Some(ticket.expose().to_owned())),
                ("frames", Some("binary".to_owned())),
            ],
        );
        let server = self.client.server().as_str();
        let connected = open_wire(server).and_then(|(wire, tcp)| {
            let address = format!("{}{path}", server.replacen("http", "ws", 1));
            Ok((shake_hands(wire, &address)?, tcp))
        });
        connected.map_err(|(reason, problem)| {
            log::debug!("no connection to a note: {problem}");
            reason
        })
    }

    fn room_ticket(&self, note: &SyncPath) -> Result<Secret> {
        #[derive(Serialize)]
        struct Body<'a> {
            file_path: &'a str,
        }
        #[derive(Deserialize)]
        struct Answer {
            ticket: Secret,
        }
        let call = Call::new(Method::Post, self.path("/collab/tickets")).repeatable();
        let answer = self.client.read(call.json(&Body {
            file_path: note.as_str(),
        }))?;
        Ok(parse_json::<Answer>(&answer)?.ticket)
    }

    fn talk(
        &self,
        socket: WebSocket<Wire>,
        mut tcp: TcpStream,
        outgoing: mpsc::Receiver<Outgoing>,
        receive: &mut impl FnMut(RoomEvent),
    ) -> Result<CloseReason, CloseReason> {
        let seal = Arc::new(Seal {
            key: CollabKey::derive(&self.key),
            vault: self.vault().clone(),
        });
        let socket: Socket = Arc::new(Mutex::new(socket));
        let own_end = Arc::new(Mutex::new(None));
        let asked = Asked::default();
        thread::Builder::new()
            .name("note room sender".to_owned())
            .spawn({
                let (socket, seal, own_end) = (socket.clone(), seal.clone(), own_end.clone());
                let asked = asked.clone();
                move || {
                    let reason = send_all(&socket, &seal, &asked, &outgoing);
                    own_end.lock().get_or_insert(reason);
                    // After a close of its own the server answers. To hang up before that could
                    // throw away what is still on its way there.
                    if reason != CloseReason::Normal {
                        socket.lock().get_ref().hang_up();
                    }
                }
            })
            .map_err(|error| {
                log::warn!("no thread for the connection to a note: {error}");
                CloseReason::Network
            })?;

        let mut arrived = vec![0; READ_BYTES];
        let mut length = 0;
        let reason = loop {
            let (events, end) = take_in(&socket, &seal, &asked, &arrived[..length]);
            events.into_iter().for_each(&mut *receive);
            if let Some(reason) = end {
                break reason;
            }
            length = match tcp.read(&mut arrived) {
                Ok(0) => break CloseReason::Network,
                Ok(length) => length,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => 0,
                Err(error) => {
                    log::debug!("the connection to a note broke: {error}");
                    break CloseReason::Network;
                }
            };
        };
        socket.lock().get_ref().hang_up();
        let own_end = *own_end.lock();
        Ok(match reason {
            CloseReason::Network => own_end.unwrap_or(reason),
            reason => reason,
        })
    }
}

/// Reads all messages that are complete with what just arrived.
fn take_in(
    socket: &Socket,
    seal: &Seal,
    asked: &Asked,
    arrived: &[u8],
) -> (Vec<RoomEvent>, Option<CloseReason>) {
    let mut socket = socket.lock();
    let mut events = Vec::new();
    if let Err(error) = socket.get_mut().take_in(arrived) {
        log::debug!("the connection to a note broke: {error}");
        return (events, Some(CloseReason::Network));
    }
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => match ControlMessage::parse(&text) {
                Ok(message) => events.push(RoomEvent::Message(message)),
                Err(error) => log::warn!("the server said something unclear in a note: {error}"),
            },
            Ok(Message::Binary(bytes)) => match ServerFrame::decode(&bytes) {
                Ok(frame) => events.push(match seal.key.open(&seal.vault, frame.payload) {
                    Ok(payload) => RoomEvent::Frame {
                        op: frame.op,
                        sender: frame.sender.to_owned(),
                        payload,
                    },
                    Err(_) => RoomEvent::Unreadable,
                }),
                Err(error) => log::debug!("skipped something in a note: {error}"),
            },
            Ok(Message::Close(frame)) => {
                if let Err(error) = socket.flush() {
                    log::trace!("the server did not wait for the end of a connection: {error}");
                }
                let code = frame.map_or(CloseCode::Normal, |frame| frame.code);
                return (events, Some(CloseReason::from_code(code.into())));
            }
            Ok(Message::Pong(answer)) => {
                if let Ok(number) = <[u8; 8]>::try_from(&answer[..]) {
                    hear_answer(asked, u64::from_be_bytes(number));
                }
            }
            Ok(Message::Ping(_) | Message::Frame(_)) => {}
            Err(SocketError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {
                return (events, None);
            }
            Err(error) => {
                log::debug!("the connection to a note broke: {error}");
                return (events, Some(CloseReason::Network));
            }
        }
    }
}

/// The server reads in order, and keeps each change before it reads the next one. So its answer also
/// stands for everything before the question.
fn hear_answer(asked: &Asked, number: u64) {
    let mut waiting = asked.lock();
    let answered = waiting.partition_point(|(asked, _)| *asked <= number);
    let answered: Vec<_> = waiting.drain(..answered).collect();
    drop(waiting);
    answered
        .into_iter()
        .for_each(|(_, on_reached)| on_reached());
}

/// Sends until the room is dropped, or something cannot be sent.
fn send_all(
    socket: &Socket,
    seal: &Seal,
    asked: &Asked,
    outgoing: &mpsc::Receiver<Outgoing>,
) -> CloseReason {
    let mut number: u64 = 0;
    let mut ask_at = Instant::now() + ASK_EVERY;
    loop {
        let wait = ask_at.saturating_duration_since(Instant::now());
        let message = match outgoing.recv_timeout(wait) {
            Ok(Outgoing::Ask(on_reached)) => {
                number += 1;
                asked.lock().push_back((number, on_reached));
                Ok(Some(ping(number)))
            }
            Ok(message) => pack(message, seal),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                ask_at = Instant::now() + ASK_EVERY;
                Ok(Some(ping(number)))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let message = match message {
            Ok(Some(message)) => message,
            Ok(None) => continue,
            Err(reason) => return reason,
        };
        if let Err(error) = socket.lock().send(message) {
            log::debug!("could not send to a note: {error}");
            return CloseReason::Network;
        }
    }
    let mut socket = socket.lock();
    if let Err(error) = socket.close(None).and_then(|()| socket.flush()) {
        log::trace!("the connection to a note ended before its close: {error}");
    }
    CloseReason::Normal
}

fn ping(number: u64) -> Message {
    Message::Ping(number.to_be_bytes().to_vec().into())
}

fn pack(message: Outgoing, seal: &Seal) -> Result<Option<Message>, CloseReason> {
    let sealed = |payload: &[u8]| {
        seal.key.seal(&seal.vault, payload).map_err(|error| {
            log::warn!("could not encrypt a change of a note: {error}");
            CloseReason::Network
        })
    };
    match message {
        Outgoing::Ask(_) => Ok(None),
        Outgoing::Frame(op, payload) => {
            let frame = encode_client_frame(op, &sealed(&payload)?);
            if frame.len() > MAX_FRAME_BYTES {
                return Err(CloseReason::TooLarge);
            }
            Ok(Some(Message::binary(frame)))
        }
        Outgoing::Compact { state, up_to } => {
            let message = encode_compact_message(&sealed(&state)?, up_to);
            Ok((message.len() <= MAX_FRAME_BYTES).then(|| Message::text(message)))
        }
    }
}

type Refused = (CloseReason, String);

fn lost(error: impl ToString) -> Refused {
    (CloseReason::Network, error.to_string())
}

fn open_wire(server: &str) -> Result<(Wire, TcpStream), Refused> {
    let url = Url::parse(server).map_err(lost)?;
    let host = url
        .host()
        .ok_or_else(|| lost(tr!("the address is not valid")))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| lost(tr!("the address is not valid")))?;
    let addresses: Vec<_> = match &host {
        Host::Domain(name) => (*name, port).to_socket_addrs().map_err(lost)?.collect(),
        Host::Ipv4(address) => vec![(*address, port).into()],
        Host::Ipv6(address) => vec![(*address, port).into()],
    };
    let mut result = Err(lost(tr!("the server has no address")));
    for address in addresses {
        result = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(lost);
        if result.is_ok() {
            break;
        }
    }
    let tcp = result?;
    tcp.set_nodelay(true).map_err(lost)?;
    tcp.set_write_timeout(Some(WRITE_TIMEOUT)).map_err(lost)?;
    tcp.set_read_timeout(Some(CONNECT_TIMEOUT)).map_err(lost)?;
    let tls = if url.scheme() == "https" {
        let name = match host {
            Host::Domain(name) => ServerName::try_from(name.to_owned()).map_err(lost)?,
            Host::Ipv4(address) => ServerName::IpAddress(IpAddr::V4(address.into())),
            Host::Ipv6(address) => ServerName::IpAddress(IpAddr::V6(address.into())),
        };
        Some(ClientConnection::new(tls_config().map_err(lost)?, name).map_err(lost)?)
    } else {
        None
    };
    let reader = tcp.try_clone().map_err(lost)?;
    let wire = Wire {
        tcp,
        tls,
        arrived: io::Cursor::default(),
        is_connecting: true,
    };
    Ok((wire, reader))
}

/// The certificates that `HttpTransport` trusts.
fn tls_config() -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

fn shake_hands(wire: Wire, address: &str) -> Result<WebSocket<Wire>, Refused> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (mut socket, _) = tungstenite::client::client_with_config(address, wire, Some(config))
        .map_err(|error| match error {
            HandshakeError::Failure(SocketError::Http(answer)) => {
                let status = answer.status().as_u16();
                let reason = match status {
                    401 => CloseReason::Unauthorized,
                    402 => CloseReason::Subscription,
                    403 => CloseReason::Forbidden,
                    429 => CloseReason::TooMany,
                    _ => CloseReason::Network,
                };
                (reason, tr!("the server answered {status}"))
            }
            HandshakeError::Failure(error) => lost(error),
            HandshakeError::Interrupted(_) => lost(tr!("the server did not answer in time")),
        })?;
    let wire = socket.get_mut();
    wire.is_connecting = false;
    wire.tcp.set_read_timeout(Some(SILENCE)).map_err(lost)?;
    Ok(socket)
}

/// The bytes of a connection, encrypted or not.
///
/// While it connects, reading waits for the server. After that, the thread that reads waits without
/// a lock and hands over what arrived, so that sending never waits for the server to say something.
struct Wire {
    tcp: TcpStream,
    tls: Option<ClientConnection>,
    arrived: io::Cursor<Vec<u8>>,
    is_connecting: bool,
}

impl Wire {
    fn take_in(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        let Some(tls) = &mut self.tls else {
            let read = usize::try_from(self.arrived.position()).unwrap_or(usize::MAX);
            let arrived = self.arrived.get_mut();
            arrived.drain(..read.min(arrived.len()));
            arrived.extend_from_slice(bytes);
            self.arrived.set_position(0);
            return Ok(());
        };
        while !bytes.is_empty() {
            if tls.read_tls(&mut bytes)? == 0 {
                break;
            }
            let state = tls.process_new_packets().map_err(io::Error::other)?;
            let start = self.arrived.get_ref().len();
            let plain = state.plaintext_bytes_to_read();
            self.arrived.get_mut().resize(start + plain, 0);
            tls.reader()
                .read_exact(&mut self.arrived.get_mut()[start..])?;
        }
        self.send_tls()
    }

    fn send_tls(&mut self) -> io::Result<()> {
        if let Some(tls) = &mut self.tls {
            while tls.wants_write() {
                tls.write_tls(&mut self.tcp)?;
            }
        }
        Ok(())
    }

    fn hang_up(&self) {
        if let Err(error) = self.tcp.shutdown(Shutdown::Both) {
            log::trace!("the connection to a note was closed already: {error}");
        }
    }
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.arrived.read(buffer)?;
            if read > 0 || buffer.is_empty() {
                return Ok(read);
            }
            self.arrived.get_mut().clear();
            self.arrived.set_position(0);
            if !self.is_connecting {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let mut bytes = vec![0; READ_BYTES];
            let length = self.tcp.read(&mut bytes)?;
            if length == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.take_in(&bytes[..length])?;
        }
    }
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Some(tls) = &mut self.tls else {
            return self.tcp.write(bytes);
        };
        let written = tls.writer().write(bytes)?;
        self.send_tls()?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send_tls()?;
        self.tcp.flush()
    }
}
