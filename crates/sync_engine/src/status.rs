use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use sync::wire::{SubscriptionBlock, VaultOverview};
use sync_client::{Error as ServerError, TransportError};

use crate::{
    ChangedKey, Error,
    trades::{Closed, Held},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub phase: Phase,
    /// Files that still have to be compared or transferred, without those that were done before.
    pub pending: usize,
    /// The first of them, by their path.
    pub next: Vec<String>,
    /// Files done since everything was last in sync. With `pending` it makes the progress.
    pub done: usize,
    pub conflicts: usize,
    pub waiting: Vec<WaitingFile>,
    /// Whether some of them wait because the vault has no space left on the server.
    pub is_full: bool,
    /// Files that went to the trash since this engine started, because the person can no longer open
    /// them.
    pub lost: usize,
    /// What this engine restricted since it started, because it traded names with something
    /// restricted.
    pub closed: Vec<Closed>,
    pub held: Vec<Held>,
    pub last_synced: Option<SystemTime>,
    /// What the server said last about who shares the vault.
    pub overview: Option<Arc<VaultOverview>>,
    /// Members who wait until a person compared the fingerprint of their new key.
    pub changed_keys: Vec<ChangedKey>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Starting,
    Syncing,
    UpToDate,
    Paused,
    /// Sync goes on by itself, at the latest at this time.
    Interrupted {
        problem: Problem,
        until: SystemTime,
    },
}

/// A file that cannot sync until something changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingFile {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Offline,
    /// The certificate of the server is refused. It holds what a person can report.
    Untrusted(String),
    /// The server answers, but not in a useful way. It holds what a person can report.
    Server(String),
    /// The server asks to wait for longer than a moment.
    Busy,
    SignedOut,
    KeysLocked,
    NoAccess,
    Plan(SubscriptionBlock),
    ServerTooOld,
    AppTooOld,
    WrongKey,
    VaultLost,
    /// The state on this device cannot be read or written.
    Device(String),
}

/// More names than this are only a number to a person.
pub(crate) const NAMED_FILES: usize = 20;
/// A longer wait is something to tell a person.
pub(crate) const SHORT_WAIT: Duration = Duration::from_secs(60);

impl Problem {
    /// Returns `None` for a short wait that a busy server asks for.
    pub(crate) fn of(error: &Error) -> Option<Self> {
        let problem = match error {
            Error::Server(ServerError::Busy { retry_after }) if *retry_after <= SHORT_WAIT => {
                return None;
            }
            Error::Server(error) => match error {
                ServerError::Offline(TransportError::Untrusted(reason)) => {
                    Self::Untrusted(reason.clone())
                }
                ServerError::Offline(TransportError::Failed(_)) => Self::Offline,
                ServerError::Busy { .. } => Self::Busy,
                ServerError::SignedOut => Self::SignedOut,
                ServerError::KeysLocked => Self::KeysLocked,
                ServerError::NoAccess(_) => Self::NoAccess,
                ServerError::PlanLimit(block) => Self::Plan(*block),
                ServerError::ServerTooOld => Self::ServerTooOld,
                ServerError::AppTooOld => Self::AppTooOld,
                ServerError::Secrets(error) => Self::Device(error.to_string()),
                error => Self::Server(error.to_string()),
            },
            Error::WrongKey => Self::WrongKey,
            Error::VaultLost => Self::VaultLost,
            error => Self::Device(error.to_string()),
        };
        Some(problem)
    }
}
