use language::tr;
use std::{io, time::Duration};

use sync::{
    CryptoError, MIN_PASSWORD_LENGTH, UnclearRule,
    wire::{ServerError, ServerErrorKind, SubscriptionBlock, WireError},
};
use thiserror::Error;

use crate::TransportError;
use secrets::SecretError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    /// The server did not answer. A request that changes something may still have arrived.
    #[error("{}", tr!("could not reach the server: {error}", error = .0))]
    Offline(#[from] TransportError),
    #[error("{}", tr!("the server had a problem and answered {status}"))]
    Unavailable { status: u16 },
    /// The server names every refusal, so this came from something else, such as a proxy in front of
    /// a server that restarts, or the sign-in page of a network. It says nothing about the account
    /// or its files. Only a server that is too old to know the request is the same with 404.
    #[error("{}", tr!("something in front of the server answered {status}"))]
    NotFromServer { status: u16 },
    /// The server refused the request before it did anything.
    #[error(
        "{}",
        tr!(
            "the server is busy and asks to wait {seconds} seconds",
            seconds = .retry_after.as_secs()
        )
    )]
    Busy { retry_after: Duration },
    /// The session has to be renewed, which does not start while the app closes.
    #[error("{}", tr!("the app is closing"))]
    Closing,
    #[error("{}", tr!("sign in to continue"))]
    SignedOut,
    /// Only the renewal of a session hears this. The client keeps it and goes on as signed out.
    #[error("{}", tr!("the account was deleted"))]
    AccountDeleted,
    #[error("{}", tr!("this is another account than the one that belongs here"))]
    OtherAccount,
    #[error("{}", tr!("the email or the password is wrong"))]
    WrongPassword,
    #[error("{}", tr!("the recovery key does not belong to this account"))]
    WrongRecoveryKey,
    #[error("{}", tr!("the password needs at least {MIN_PASSWORD_LENGTH} characters"))]
    PasswordTooShort,
    /// The session is valid, but the key that opens the account's vaults is not on this device.
    #[error("{}", tr!("enter your password to open the encryption keys on this device"))]
    KeysLocked,
    #[error("{}", tr!("you do not have access"))]
    NoAccess(ServerError),
    #[error("{}", tr!("the plan of this account does not include sync or has expired"))]
    PlanLimit(SubscriptionBlock),
    #[error("{}", tr!("this account has as many vaults on the server as it can have"))]
    TooManyVaults,
    #[error(
        "{}", tr!("this account is signed in on as many devices as it can have. Sign out on one \
                   of them first"))]
    TooManyDevices,
    #[error("{}", tr!("the server is too old for this version of the app"))]
    ServerTooOld,
    #[error("{}", tr!("this version of the app is too old for the server. Update Pitaya first"))]
    AppTooOld,
    #[error("{}", tr!("this server does not offer access for agents"))]
    NoAgentAccess,
    #[error("{}", tr!("the file changed on the server"))]
    VersionConflict,
    #[error("{}", tr!("the server no longer has the changes since the last sync"))]
    CursorExpired,
    #[error("{}", tr!("the server does not have this"))]
    NotFound,
    #[error("{}", tr!("the file is larger than the server accepts"))]
    TooLarge,
    #[error("{}", tr!("the vault has no space left on the server"))]
    VaultFull,
    #[error("{}", tr!("the disk of the server is full. Whoever runs the server has to make room"))]
    ServerFull,
    #[error("{}", tr!("the server sent more than this can be"))]
    AnswerTooLong,
    #[error("{}", tr!("a photo has to be a PNG, JPEG, GIF or WebP picture"))]
    UnknownPicture,
    /// The browser did not come back in time, or its code no longer counts.
    #[error("{}", tr!("the sign-in took too long. Try again"))]
    SignInExpired,
    #[error("{}", tr!("the app cannot wait for the answer of the browser: {error}", error = .0))]
    Browser(io::Error),
    #[error("{}", tr!("this invitation is for another account"))]
    InviteForAnother,
    #[error(transparent)]
    Rejected(ServerError),
    #[error(
        "{}",
        tr!("the server sent an answer this version does not understand: {error}", error = .0)
    )]
    Unexpected(#[from] WireError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    UnclearRule(#[from] UnclearRule),
    #[error(transparent)]
    Secrets(#[from] SecretError),
}

impl Error {
    pub(crate) fn from_status(error: ServerError, retry_after: Option<Duration>) -> Self {
        const DEFAULT_WAIT: Duration = Duration::from_secs(5);
        if let ServerErrorKind::Subscription(block) = error.kind {
            return Self::PlanLimit(block);
        }
        if error.is_version_conflict() {
            return Self::VersionConflict;
        }
        if error.is_cursor_expired() {
            return Self::CursorExpired;
        }
        match error.code.as_deref() {
            Some("account_deleted") => return Self::AccountDeleted,
            Some("code_invalid") => return Self::SignInExpired,
            Some("invite_wrong_account") => return Self::InviteForAnother,
            _ => {}
        }
        let is_named = !matches!(error.code.as_deref(), None | Some("route_not_found"));
        let is_busy = error.status == 429 || error.code.as_deref() == Some("server_busy");
        match error.status {
            status @ (401 | 403 | 404) if !is_named => Self::NotFromServer { status },
            401 => Self::SignedOut,
            403 => Self::NoAccess(error),
            404 => Self::NotFound,
            413 => Self::TooLarge,
            507 if error.code.as_deref() == Some("storage_full") => Self::ServerFull,
            507 => Self::VaultFull,
            _ if is_busy => Self::Busy {
                retry_after: retry_after.unwrap_or(DEFAULT_WAIT),
            },
            400..=499 => Self::Rejected(error),
            status => Self::Unavailable { status },
        }
    }

    /// Whether the server does not know the request, which something in front of it can say too.
    pub fn is_unknown_request(&self) -> bool {
        matches!(self, Self::NotFound | Self::NotFromServer { status: 404 })
    }

    /// Says which limit it is when the server refused the request because of one.
    pub(crate) fn at_limit(self, limit: Self) -> Self {
        match self.code() {
            Some("limit_reached") => limit,
            _ => self,
        }
    }

    /// What the server calls it.
    pub(crate) fn code(&self) -> Option<&str> {
        match self {
            Self::NoAccess(error) | Self::Rejected(error) => error.code.as_deref(),
            _ => None,
        }
    }

    /// Whether the same request can succeed later without anyone changing something.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            Self::Offline(_)
                | Self::Unavailable { .. }
                | Self::NotFromServer { .. }
                | Self::Busy { .. }
                | Self::Closing
        )
    }
}
