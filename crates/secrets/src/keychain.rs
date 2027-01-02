use language::tr;
use zeroize::Zeroizing;

use crate::{SecretError, SecretStore};

/// The keychain of the operating system.
pub struct Keychain {
    service: String,
}

impl Keychain {
    /// The app uses one of [`services`](crate::services).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, name).map_err(keychain_error)
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.entry(name)?.get_secret() {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        self.entry(name)?.set_secret(value).map_err(keychain_error)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

/// Some errors of the library carry the stored value, so only their kind is passed on.
fn keychain_error(error: keyring::Error) -> SecretError {
    SecretError(match error {
        keyring::Error::PlatformFailure(error) | keyring::Error::NoStorageAccess(error) => {
            error.to_string()
        }
        keyring::Error::TooLong(..) => tr!("the value is too long").into(),
        keyring::Error::Ambiguous(_) => tr!("more than one entry has the same name").into(),
        _ => tr!("the entry cannot be read").into(),
    })
}
