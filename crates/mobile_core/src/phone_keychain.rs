use std::sync::Arc;

use secrets::{SecretError, SecretStore};
use zeroize::Zeroizing;

/// The secure storage of the phone, which Swift and Kotlin write. It holds the session and the keys
/// of the account.
#[uniffi::export(with_foreign)]
pub trait PhoneKeychain: Send + Sync {
    /// Nothing when there is no such entry.
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, KeychainFailure>;
    fn write(&self, name: String, value: Vec<u8>) -> Result<(), KeychainFailure>;
    /// Without the entry there is nothing to do.
    fn remove(&self, name: String) -> Result<(), KeychainFailure>;
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum KeychainFailure {
    #[error("{reason}")]
    Refused { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for KeychainFailure {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Refused {
            reason: error.reason,
        }
    }
}

impl From<KeychainFailure> for SecretError {
    fn from(failure: KeychainFailure) -> Self {
        Self(failure.to_string())
    }
}

pub(crate) struct PhoneSecrets(pub Arc<dyn PhoneKeychain>);

impl SecretStore for PhoneSecrets {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(self.0.read(name.to_owned())?.map(Zeroizing::new))
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        Ok(self.0.write(name.to_owned(), value.to_vec())?)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        Ok(self.0.remove(name.to_owned())?)
    }
}
