//! Text that must not be seen, and the keychain of the system that keeps it between two starts of the
//! app.

#[cfg_attr(target_os = "linux", path = "secret_service.rs")]
mod keychain;

use language::tr;
use std::{collections::HashMap, fmt};

use parking_lot::Mutex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;
use zeroize::Zeroizing;

pub use keychain::Keychain;

language::translations!();

/// Text that never appears in debug output and leaves memory when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

/// A password as a person typed it.
pub type Password = Secret;

impl Secret {
    pub fn new(text: impl Into<Zeroizing<String>>) -> Self {
        Self(text.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("the keychain is not available: {reason}", reason = .0))]
pub struct SecretError(pub String);

/// Where a session is kept between two starts of the app. Each name holds one value.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError>;
    fn delete(&self, name: &str) -> Result<(), SecretError>;
}

/// The names under which the system lists what Pitaya keeps. Another name would sign people out.
pub mod services {
    pub const SYNC: &str = "Pitaya Sync";
    pub const PLUGINS: &str = "Pitaya Plugins";
    pub const MODELS: &str = "Pitaya AI";
    pub const IMPORT: &str = "Pitaya Import";
}

/// Secrets that end with the process.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, Zeroizing<Vec<u8>>>>);

impl SecretStore for MemorySecrets {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(self.0.lock().get(name).cloned())
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        let value = Zeroizing::new(value.to_vec());
        self.0.lock().insert(name.to_owned(), value);
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        self.0.lock().remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::services;

    #[test]
    fn the_names_in_the_keychain_never_change() {
        assert_eq!(
            [
                services::SYNC,
                services::PLUGINS,
                services::MODELS,
                services::IMPORT
            ],
            [
                "Pitaya Sync",
                "Pitaya Plugins",
                "Pitaya AI",
                "Pitaya Import"
            ]
        );
    }
}
