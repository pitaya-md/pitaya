use thiserror::Error;

/// What stops a whole round of syncing, instead of one file.
#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Server(#[from] sync_client::Error),
    #[error("the sync state of the vault cannot be read or written: {0}")]
    State(#[from] rusqlite::Error),
    #[error("the sync state of the vault was written by a newer version of the app")]
    NewerState,
    #[error("the sync state of the vault holds {0:?}, which this version cannot read")]
    InvalidState(String),
    #[error(transparent)]
    Vault(vault::Error),
    #[error("the folder of the vault is missing")]
    VaultLost,
    #[error("the key of the vault does not open its files")]
    WrongKey,
    #[error("sync was stopped")]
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
