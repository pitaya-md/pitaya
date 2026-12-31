use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
};

use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use test_window::TestWindow;

use crate::support::{init, plugin, start, wait_until};

fn answer(stream: TcpStream, port: u16) {
    let mut lines = BufReader::new(&stream).lines().map(Result::unwrap);
    let path = lines.next().unwrap().split(' ').nth(1).unwrap().to_owned();
    let has_key = lines
        .take_while(|line| !line.is_empty())
        .any(|line| line.to_lowercase().starts_with("authorization"));
    let (status, header) = match path.as_str() {
        "/moved" => (
            "302 Found",
            format!("location: http://localhost:{port}/end"),
        ),
        "/file" => ("302 Found", "location: file:///etc/hosts".to_owned()),
        _ => ("200 OK", "x-end: yes".to_owned()),
    };
    let body = format!("{path} {has_key}");
    let length = body.len();
    write!(
        &stream,
        "HTTP/1.1 {status}\r\n{header}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
    )
    .unwrap();
}

const ASKS: &str = "
const { requestUrl } = require('obsidian')
const ask = (path) => requestUrl({ url: `http://127.0.0.1:PORT${path}`, headers: { Authorization: 'key' } })
    .then((answer) => `${answer.status} ${answer.text}`, () => 'refused')
this.app.workspace.onLayoutReady(async () => {
    const answers = [await ask('/direct'), await ask('/moved'), await ask('/file')]
    await this.app.vault.adapter.write('Web.md', answers.join(', '))
})";

#[gpui::test]
fn redirects_stay_on_the_web_and_leave_keys_behind(cx: &mut TestAppContext) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in server.incoming() {
            answer(stream.unwrap(), port);
        }
    });
    let window = TestWindow::new(&[], init, cx);
    let code = ASKS.replace("PORT", &port.to_string());
    start(&window, plugin("web", &code), cx);
    wait_until("all answers are there", cx, |_| {
        window.on_disk("Web.md").is_some()
    });
    assert_eq!(
        window.on_disk("Web.md").as_deref(),
        Some("200 /direct true, 200 /end false, refused")
    );
}
