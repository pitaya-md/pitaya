use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

use sync_client::{Method, Request, Transport};
use url::Url;

use crate::{TestServer, rooms::Rooms};

/// The server behind a real socket on this computer, over plain HTTP.
pub struct Socket {
    pub url: String,
    rooms: Rooms,
}

impl Socket {
    /// Loses what is written in all open notes from now on, although the others there still get it.
    pub fn forget_changes(&self) {
        self.rooms.forget_changes();
    }

    /// Lets the connections to notes hang, as when a network goes away: nothing goes through any more,
    /// and nobody hears that. `false` lets what waited through.
    pub fn hang_rooms(&self, hangs: bool) {
        self.rooms.hang(hangs);
    }

    /// Refuses more connections of one person to notes that are edited together.
    pub fn limit_rooms(&self, connections: usize) {
        self.rooms.limit(connections);
    }

    /// Ends the connections of a person to notes that are edited together.
    pub fn close_rooms(&self, email: &str, code: u16) {
        self.rooms.close(email, code);
    }
}

impl TestServer {
    pub fn listen(&self) -> io::Result<Socket> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = self.clone();
        let base = url.clone();
        let rooms = Rooms::default();
        let served = rooms.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (server, base, rooms) = (server.clone(), base.clone(), served.clone());
                thread::spawn(move || while serve(&server, &rooms, &base, &stream).is_ok() {});
            }
        });
        Ok(Socket { url, rooms })
    }
}

fn serve(server: &TestServer, rooms: &Rooms, base: &str, stream: &TcpStream) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut parts = line.split_whitespace();
    let method = match parts.next() {
        Some("GET") => Method::Get,
        Some("POST") => Method::Post,
        Some("PUT") => Method::Put,
        Some("PATCH") => Method::Patch,
        Some("DELETE") => Method::Delete,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    let mut length = 0;
    let mut socket_key = None;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        let Some((name, value)) = header.trim_end().split_once(": ") else {
            break;
        };
        if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().map_err(io::Error::other)?;
        }
        if name.eq_ignore_ascii_case("sec-websocket-key") {
            socket_key = Some(value.to_owned());
        }
        const KNOWN: [&str; 8] = [
            "Authorization",
            "X-Device-ID",
            "X-File-Path",
            "X-File-Path-Encoding",
            "X-Local-Hash",
            "X-Base-Version",
            "Last-Event-ID",
            "Accept",
        ];
        if let Some(name) = KNOWN.iter().find(|known| known.eq_ignore_ascii_case(name)) {
            headers.push((*name, value.to_owned().into()));
        }
    }
    if let Some(key) = socket_key {
        let url = Url::parse(&format!("{base}{target}")).map_err(io::Error::other)?;
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        rooms.serve(server, &query, &key, stream)?;
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let response = server.send(Request {
        method,
        url: format!("{base}{target}"),
        headers,
        body: Some(body.into()),
        timeout: Duration::ZERO,
    });
    let mut response = response.map_err(io::Error::other)?;
    let mut body = Vec::new();
    response.body.read_to_end(&mut body)?;
    let mut answer = format!("HTTP/1.1 {} Answer\r\n", response.status);
    for (name, value) in &response.headers {
        answer.push_str(&format!("{name}: {value}\r\n"));
    }
    if response.status != 204 {
        answer.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    answer.push_str("\r\n");
    // Two writes would wait for the other side to confirm the first one.
    let answer = [answer.as_bytes(), &body].concat();
    let mut stream = stream;
    stream.write_all(&answer)
}
