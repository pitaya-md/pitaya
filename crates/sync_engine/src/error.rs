use language::tr;
use thiserror::Error;

/// What stops a whole round of syncing, instead of one file.
#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Server(#[from] sync_client::Error),
    #[error(
        "{}",
        tr!("the sync state of the vault cannot be read or written: {error}", error = .0)
    )]
    State(#[from] rusqlite::Error),
    #[error("{}", tr!("the sync state of the vault was written by a newer version of the app"))]
    NewerState,
    #[error("{}", tr!("the sync state of the vault holds {value:?}, which this version cannot \
                       read", value = .0))]
    InvalidState(String),
    #[error(transparent)]
    Vault(vault::Error),
    #[error("{}", tr!("the folder of the vault is missing"))]
    VaultLost,
    #[error("{}", tr!("the key of the vault does not open its files"))]
    WrongKey,
    #[error("{}", tr!("sync was stopped"))]
    Stopped,
}

impl From<vault::Error> for Error {
    fn from(error: vault::Error) -> Self {
        match error {
            vault::Error::Closed => Self::Stopped,
            error => Self::Vault(error),
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
