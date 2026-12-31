#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    net::{TcpListener, TcpStream, UdpSocket},
    os::unix::net::UnixStream,
    process::Command,
    thread,
};

use pretty_assertions::assert_eq;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

fn reach_out(address: std::net::SocketAddr) -> Vec<(&'static str, Option<ErrorKind>)> {
    let made = concat!(env!("CARGO_TARGET_TMPDIR"), "/made");
    vec![
        ("read a file", File::open(FILE).err().map(|e| e.kind())),
        ("make a file", File::create(made).err().map(|e| e.kind())),
        ("ask about", fs::metadata(FILE).err().map(|e| e.kind())),
        ("list", fs::read_dir("/").err().map(|e| e.kind())),
        ("remove", fs::remove_file(made).err().map(|e| e.kind())),
        ("tcp", TcpStream::connect(address).err().map(|e| e.kind())),
        ("udp", UdpSocket::bind("[::1]:0").err().map(|e| e.kind())),
        ("unix", UnixStream::pair().err().map(|e| e.kind())),
        (
            "start",
            Command::new("true").spawn().err().map(|e| e.kind()),
        ),
    ]
}

#[test]
fn only_what_is_open_can_be_used() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let inside = thread::spawn(move || {
        let mut open = File::open(FILE).unwrap();
        sandbox::enter().unwrap();
        let mut text = String::new();
        open.read_to_string(&mut text).unwrap();
        let later = thread::spawn(move || reach_out(address)).join().unwrap();
        (text, reach_out(address), later)
    });
    let (text, own, later) = inside.join().unwrap();
    assert!(text.contains("name = \"sandbox\""));
    let refused = Some(ErrorKind::PermissionDenied);
    for (what, error) in own.into_iter().chain(later) {
        assert_eq!(error, refused, "{what}");
    }
    assert!(File::open(FILE).is_ok(), "other threads stay as they are");
}
