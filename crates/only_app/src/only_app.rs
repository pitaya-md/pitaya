//! Keeps to one app for each data folder on systems that start another one for every link. The second
//! app hands over what it was asked to open and ends.

#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod channel;

use language::tr;
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, TryLockError},
    io::{self, Read as _, Write as _},
    net::Shutdown,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use thiserror::Error;

use channel::{Listener, Stream};

language::translations!();

const LOCK: &str = "app.lock";
/// Saving can take a while in an app that is ending.
const LONGEST_WAIT: Duration = Duration::from_secs(10);
const ASK_AGAIN: Duration = Duration::from_millis(50);
const ANSWER_TIME: Duration = Duration::from_secs(2);
/// Shorter, so that an app never does what the other one has given up on and asks again.
const DECISION_TIME: Duration = Duration::from_millis(1500);
const LONGEST_REQUEST: u64 = 1024 * 1024;
const ACCEPTED: u8 = 1;

#[derive(Debug, Error)]
pub enum ClaimError {
    #[error("{}", tr!("cannot write into {folder}: {error}"))]
    Folder { folder: String, error: io::Error },
    #[error("{}", tr!("a path cannot be handed over: {error}", error = .0))]
    Encoding(io::Error),
    #[error("{}", tr!("Pitaya is running already and does not answer: {error}", error = .0))]
    NoAnswer(io::Error),
}

/// What another start of the app was asked to open. When this is dropped without being accepted, the
/// other app asks again or takes the place of this one.
pub struct Request {
    pub wanted: Vec<OsString>,
    answer: mpsc::Sender<()>,
}

impl Request {
    /// False when the other app does not wait any more. It asks again then.
    pub fn accept(&self) -> bool {
        self.answer.send(()).is_ok()
    }
}

/// Another app can start once this is dropped or the process ends.
pub struct OnlyApp {
    pub requests: Receiver<Request>,
    _lock: Option<File>,
}

impl OnlyApp {
    /// Nothing when another app took over what is `wanted`. Paths have to be absolute, because the
    /// other app was started in another folder.
    pub fn claim<'a>(
        folder: &Path,
        wanted: impl IntoIterator<Item = &'a OsStr>,
    ) -> Result<Option<Self>, ClaimError> {
        let failed = |error| ClaimError::Folder {
            folder: folder.display().to_string(),
            error,
        };
        fs::create_dir_all(folder).map_err(failed)?;
        let lock = File::create(folder.join(LOCK)).map_err(failed)?;
        let wanted = wanted.into_iter().map(channel::encode);
        let wanted = wanted.collect::<io::Result<Vec<_>>>();
        let request = wanted.map_err(ClaimError::Encoding)?.join(&0);
        let started = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Some(Self::listen(folder, lock))),
                Err(TryLockError::Error(error)) => {
                    log::warn!("a second app will not be noticed: {error}");
                    return Ok(Some(Self {
                        requests: async_channel::unbounded().1,
                        _lock: None,
                    }));
                }
                Err(TryLockError::WouldBlock) => {}
            }
            match hand_over(folder, &request) {
                Ok(()) => return Ok(None),
                Err(error) if started.elapsed() > LONGEST_WAIT => {
                    return Err(ClaimError::NoAnswer(error));
                }
                Err(_) => thread::sleep(ASK_AGAIN),
            }
        }
    }

    fn listen(folder: &Path, lock: File) -> Self {
        let (sender, requests) = async_channel::unbounded();
        match Listener::open(folder) {
            Ok(listener) => {
                thread::spawn(move || receive_all(&listener, &sender));
            }
            Err(error) => log::warn!("links cannot reach this app: {error}"),
        }
        Self {
            requests,
            _lock: Some(lock),
        }
    }
}

fn hand_over(folder: &Path, request: &[u8]) -> io::Result<()> {
    let mut stream = limited(channel::connect(folder)?)?;
    stream.write_all(request)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = [0];
    stream.read_exact(&mut answer)
}

fn limited(stream: Stream) -> io::Result<Stream> {
    stream.set_read_timeout(Some(ANSWER_TIME))?;
    stream.set_write_timeout(Some(ANSWER_TIME))?;
    Ok(stream)
}

fn receive_all(listener: &Listener, sender: &Sender<Request>) {
    while !sender.is_closed() {
        let stream = listener.accept().and_then(limited);
        if let Err(error) = stream.and_then(|stream| receive(listener, stream, sender)) {
            log::warn!("a request of another app was lost: {error}");
        }
    }
}

fn receive(listener: &Listener, mut stream: Stream, sender: &Sender<Request>) -> io::Result<()> {
    listener.check(&mut stream)?;
    let mut bytes = Vec::new();
    (&stream).take(LONGEST_REQUEST).read_to_end(&mut bytes)?;
    let wanted = bytes.split(|byte| *byte == 0).filter(|it| !it.is_empty());
    let wanted = wanted.map(channel::decode).collect::<io::Result<_>>()?;
    let (answer, accepted) = mpsc::channel();
    let request = Request { wanted, answer };
    if sender.try_send(request).is_ok() && accepted.recv_timeout(DECISION_TIME).is_ok() {
        stream.write_all(&[ACCEPTED])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn claim(folder: &Path, wanted: &[&str]) -> Option<OnlyApp> {
        OnlyApp::claim(folder, wanted.iter().map(OsStr::new)).unwrap()
    }

    #[test]
    fn a_second_app_hands_over_what_it_was_asked_for_and_ends() {
        let data = tempfile::tempdir().unwrap();
        let first = claim(data.path(), &[]).expect("no other app runs");
        let wanted = [
            "/notes/Minhas anotações",
            "pitaya://sync/checkout-complete?a=b",
        ];
        thread::scope(|scope| {
            for wanted in [&wanted[..], &[]] {
                let second = scope.spawn(|| claim(data.path(), wanted));
                let request = first.requests.recv_blocking().unwrap();
                assert_eq!(request.wanted, wanted);
                assert!(request.accept());
                assert!(second.join().unwrap().is_none());
            }
        });
    }

    #[test]
    fn a_second_app_takes_the_place_of_one_that_is_ending() {
        let data = tempfile::tempdir().unwrap();
        let first = claim(data.path(), &[]).expect("no other app runs");
        thread::scope(|scope| {
            let second = scope.spawn(|| claim(data.path(), &[]));
            drop(first.requests.recv_blocking().unwrap());
            drop(first);
            assert!(second.join().unwrap().is_some());
        });
    }
}
