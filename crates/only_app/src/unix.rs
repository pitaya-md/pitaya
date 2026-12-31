//! A socket in the data folder, which only its owner can write to.

use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::{
        ffi::{OsStrExt as _, OsStringExt as _},
        net::UnixListener,
    },
    path::Path,
};

pub(crate) use std::os::unix::net::UnixStream as Stream;

const SOCKET: &str = "app.sock";

pub(crate) struct Listener(UnixListener);

impl Listener {
    /// Only the app that has the lock may call it, because it replaces the socket of an app that
    /// crashed.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let socket = folder.join(SOCKET);
        match fs::remove_file(&socket) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => UnixListener::bind(&socket).map(Self),
        }
    }

    pub fn accept(&self) -> io::Result<Stream> {
        Ok(self.0.accept()?.0)
    }

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "Windows has something to check here"
    )]
    pub fn check(&self, _: &mut Stream) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn connect(folder: &Path) -> io::Result<Stream> {
    Stream::connect(folder.join(SOCKET))
}

#[expect(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub(crate) fn encode(text: &OsStr) -> io::Result<Vec<u8>> {
    Ok(text.as_bytes().to_vec())
}

#[expect(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub(crate) fn decode(bytes: &[u8]) -> io::Result<OsString> {
    Ok(OsString::from_vec(bytes.to_vec()))
}
