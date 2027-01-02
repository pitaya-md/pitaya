use async_io::block_on;
use language::tr;
use oo7::dbus::{Item, Service};
use zeroize::Zeroizing;

use crate::{SecretError, SecretStore};

/// The keychain of the desktop, over the Secret Service. `oo7::Keyring` is not used, because in a
/// sandbox it keeps secrets in a file of its own.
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

    /// The names that the crate `keyring` gives an entry. Others would lose what people stored.
    fn attributes<'a>(&'a self, name: &'a str) -> [(&'static str, &'a str); 3] {
        [
            ("service", &self.service),
            ("username", name),
            ("target", "default"),
        ]
    }

    /// The entry can be in any collection, because people can choose another default one.
    async fn find(&self, name: &str, system: &Service) -> Result<Option<Item>, KeychainError> {
        let mut found: Option<Item> = None;
        for collection in system.collections().await? {
            for item in collection.search_items(&self.attributes(name)).await? {
                // Some services list a collection twice, as itself and as the default one.
                match &found {
                    Some(known) if known.path() != item.path() => {
                        return Err(KeychainError::Ambiguous);
                    }
                    _ => found = Some(item),
                }
            }
        }
        if let Some(item) = &found
            && item.is_locked().await?
        {
            item.unlock(None).await?;
        }
        Ok(found)
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        in_keychain(async |system| {
            let Some(item) = self.find(name, system).await? else {
                return Ok(None);
            };
            let secret = item.secret().await?;
            Ok(Some(Zeroizing::new(secret.as_bytes().to_vec())))
        })
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        in_keychain(async |system| {
            if let Some(item) = self.find(name, system).await? {
                return Ok(item.set_secret(value).await?);
            }
            let collection = system.default_collection().await?;
            if collection.is_locked().await? {
                collection.unlock(None).await?;
            }
            let label = format!("{name}@{}", self.service);
            let attributes = self.attributes(name);
            collection
                .create_item(&label, &attributes, value, true, None)
                .await?;
            Ok(())
        })
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        in_keychain(async |system| {
            if let Some(item) = self.find(name, system).await? {
                item.delete(None).await?;
            }
            Ok(())
        })
    }
}

enum KeychainError {
    Ambiguous,
    System(oo7::dbus::Error),
}

impl From<oo7::dbus::Error> for KeychainError {
    fn from(error: oo7::dbus::Error) -> Self {
        Self::System(error)
    }
}

fn in_keychain<T>(
    work: impl AsyncFnOnce(&Service) -> Result<T, KeychainError>,
) -> Result<T, SecretError> {
    let done = block_on(async { work(&Service::new().await?).await });
    done.map_err(|error| {
        SecretError(match error {
            KeychainError::Ambiguous => tr!("more than one entry has the same name").into(),
            KeychainError::System(error) => error.to_string(),
        })
    })
}
