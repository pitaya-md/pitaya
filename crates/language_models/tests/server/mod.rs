//! A server on this computer that answers with fixed text.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
};

use serde_json::Value;

pub struct Received {
    /// The names are in small letters.
    pub headers: HashMap<String, String>,
    pub body: Value,
}

/// Gives one answer for each connection.
pub fn server(answers: Vec<(&'static str, String)>) -> (String, JoinHandle<Vec<Received>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let answer = |(status, text): (&str, String)| {
            let mut stream = listener.accept().unwrap().0;
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut headers = HashMap::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let Some((name, value)) = line.trim_end().split_once(": ") else {
                    if line.trim_end().is_empty() {
                        break;
                    }
                    continue;
                };
                headers.insert(name.to_lowercase(), value.to_owned());
            }
            let length = headers.get("content-length");
            let length = length.map_or(0, |length| length.parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\n\r\n{text}"
            )
            .unwrap();
            Received {
                headers,
                body: serde_json::from_slice(&body).unwrap_or_default(),
            }
        };
        answers.into_iter().map(answer).collect()
    });
    (address, server)
}

pub fn events(events: &[Value]) -> String {
    let events = events
        .iter()
        .map(|event| format!("event: x\ndata: {event}\n\n"));
    events.collect()
}
