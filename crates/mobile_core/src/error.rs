use sync_client::{Error as ServerError, InvalidInviteLink, InvalidServerUrl};
use vault::PathError;

/// What went wrong, for the app to choose what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Problem {
    BadAddress,
    Offline,
    Busy,
    SignedOut,
    SignInExpired,
    WrongPassword,
    WrongRecoveryKey,
    KeysLocked,
    NoAccess,
    PlanLimit,
    TooManyVaults,
    TooManyDevices,
    ServerTooOld,
    NotFound,
    /// The folder of a vault, or a file in it, is not there.
    Missing,
    AlreadyExists,
    Vault,
    Other,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("{reason}")]
    Failed { problem: Problem, reason: String },
}

impl CoreError {
    pub(crate) fn new(problem: Problem, error: &dyn std::error::Error) -> Self {
        Self::Failed {
            problem,
            reason: error.to_string(),
        }
    }
}

impl From<vault::Error> for CoreError {
    fn from(error: vault::Error) -> Self {
        let problem = match &error {
            vault::Error::NotFound(_) | vault::Error::RootLost(_) => Problem::Missing,
            vault::Error::AlreadyExists(_) => Problem::AlreadyExists,
            _ => Problem::Vault,
        };
        Self::new(problem, &error)
    }
}

impl From<PathError> for CoreError {
    fn from(error: PathError) -> Self {
        Self::new(Problem::Vault, &error)
    }
}

impl From<InvalidServerUrl> for CoreError {
    fn from(error: InvalidServerUrl) -> Self {
        Self::new(Problem::BadAddress, &error)
    }
}

impl From<InvalidInviteLink> for CoreError {
    fn from(error: InvalidInviteLink) -> Self {
        Self::new(Problem::BadAddress, &error)
    }
}

impl From<ServerError> for CoreError {
    fn from(error: ServerError) -> Self {
        let problem = match &error {
            ServerError::Offline(_) | ServerError::Unavailable { .. } => Problem::Offline,
            ServerError::Busy { .. } => Problem::Busy,
            ServerError::SignedOut => Problem::SignedOut,
            ServerError::SignInExpired => Problem::SignInExpired,
            ServerError::WrongPassword => Problem::WrongPassword,
            ServerError::WrongRecoveryKey => Problem::WrongRecoveryKey,
            ServerError::KeysLocked => Problem::KeysLocked,
            ServerError::NoAccess(_) => Problem::NoAccess,
            ServerError::PlanLimit(_) => Problem::PlanLimit,
            ServerError::TooManyVaults => Problem::TooManyVaults,
            ServerError::TooManyDevices => Problem::TooManyDevices,
            ServerError::ServerTooOld => Problem::ServerTooOld,
            ServerError::NotFound => Problem::NotFound,
            _ => Problem::Other,
        };
        Self::new(problem, &error)
    }
}

/// For answers with too many parts for a record.
pub(crate) fn json(value: &impl serde::Serialize) -> Result<String, CoreError> {
    serde_json::to_string(value).map_err(|error| CoreError::new(Problem::Other, &error))
}
