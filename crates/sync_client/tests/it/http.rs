//! The real transport against a socket.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use sync_client::{HttpTransport, Method, Request, Transport};

const BODY: usize = 20 << 20;

#[derive(Clone, Copy)]
enum Server {
    /// Answers without reading the body.
    Refuses(&'static str),
    Takes,
    /// Reads the body, and never says that it wants it.
    TakesInSilence,
}

/// Answers one request per item, each on a connection of its own.
fn upload<const N: usize>(servers: [Server; N], uploads: usize) -> Vec<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/files", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for server in servers {
            let mut stream = listener.accept().unwrap().0;
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let asks = reader
                .by_ref()
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .filter(|line| line.to_lowercase().starts_with("expect:"))
                .count()
                > 0;
            let status = match server {
                Server::Refuses(status) => status,
                Server::Takes | Server::TakesInSilence => {
                    if asks && matches!(server, Server::Takes) {
                        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                    }
                    reader.read_exact(&mut vec![0; BODY]).unwrap();
                    "201 Created"
                }
            };
            let answer =
                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    let transport = HttpTransport::new("test");
    let answers = (0..uploads)
        .map(|_| {
            let answer = transport.send(Request {
                method: Method::Post,
                url: url.clone(),
                headers: Vec::new(),
                body: Some(vec![7; BODY].into()),
                timeout: Duration::from_secs(20),
            });
            answer.unwrap().status
        })
        .collect();
    server.join().unwrap();
    answers
}

/// Without this the app says that it is offline when the server only asks to wait.
#[test]
fn an_upload_that_the_server_refuses_unread_gets_the_answer() {
    let servers = [Server::Refuses("429 Too Many Requests"), Server::Takes];
    assert_eq!(upload(servers, 2), [429, 201]);
}

#[test]
fn an_upload_arrives_at_a_server_that_does_not_know_the_question() {
    let start = Instant::now();
    assert_eq!(upload([Server::TakesInSilence], 1), [201]);
    assert!(start.elapsed() < Duration::from_secs(10));
    let servers = [Server::Refuses("417 Expectation Failed"), Server::Takes];
    assert_eq!(upload(servers, 1), [201]);
}
