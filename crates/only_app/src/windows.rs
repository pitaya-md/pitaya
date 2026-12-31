//! A connection inside of this computer. Any program can make one, so each side starts with a secret
//! from a file in the data folder, which belongs to the user.

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read as _, Write as _},
    net::{Ipv4Addr, TcpListener},
    path::Path,
};

pub(crate) use std::net::TcpStream as Stream;

const ADDRESS: &str = "app.port";
const SECRET_BYTES: usize = 32;

pub(crate) struct Listener {
    listener: TcpListener,
    secret: [u8; SECRET_BYTES],
}

impl Listener {
    /// Only the app that has the lock may call it, because it replaces the address of an app that
    /// crashed.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let file = folder.join(ADDRESS);
        match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut secret = [0; SECRET_BYTES];
        getrandom::fill(&mut secret).map_err(io::Error::other)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        fs::write(file, [&port.to_be_bytes()[..], &secret].concat())?;
        Ok(Self { listener, secret })
    }

    pub fn accept(&self) -> io::Result<Stream> {
        Ok(self.listener.accept()?.0)
    }

    pub fn check(&self, stream: &mut Stream) -> io::Result<()> {
        let mut secret = [0; SECRET_BYTES];
        stream.read_exact(&mut secret)?;
        if secret == self.secret {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
}

pub(crate) fn connect(folder: &Path) -> io::Result<Stream> {
    let address = fs::read(folder.join(ADDRESS))?;
    let (port, secret) = address
        .split_first_chunk::<2>()
        .filter(|(_, secret)| secret.len() == SECRET_BYTES)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut stream = Stream::connect((Ipv4Addr::LOCALHOST, u16::from_be_bytes(*port)))?;
    stream.write_all(secret)?;
    Ok(stream)
}

pub(crate) fn encode(text: &OsStr) -> io::Result<Vec<u8>> {
    let text = text.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(text.as_bytes().to_vec())
}

pub(crate) fn decode(bytes: &[u8]) -> io::Result<OsString> {
    let text = String::from_utf8(bytes.to_vec()).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(text.into())
}
