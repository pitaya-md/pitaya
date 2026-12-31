use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use parking_lot::Mutex;
use secrets::{Secret, SecretError, SecretStore};
use zeroize::Zeroizing;

/// What a provider asks for before each request. The token goes to that provider and nowhere else.
pub trait Credential: Send + Sync {
    /// The token to use now. Can block, to renew one that ended.
    fn token(&self) -> Result<Secret, CredentialError>;

    /// The provider did not accept this token. Gives another one, if there is any.
    fn renew(&self, refused: &Secret) -> Result<Secret, CredentialError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialError {
    /// Only the person can help.
    SignedOut,
    /// The account is still good, and the token could not be renewed now.
    Unreachable,
    /// The keychain did not answer, so nobody knows whether there is an account.
    Unreadable,
}

/// A key that the person made at the provider.
pub struct ApiKey(Secret);

impl ApiKey {
    /// Nothing when this cannot be a key, because a header cannot hold it.
    pub fn new(key: &str) -> Option<Self> {
        let key = key.trim();
        let is_key = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_graphic());
        is_key.then(|| Self(Secret::new(key.to_owned())))
    }
}

impl Credential for ApiKey {
    fn token(&self) -> Result<Secret, CredentialError> {
        Ok(self.0.clone())
    }

    fn renew(&self, _: &Secret) -> Result<Secret, CredentialError> {
        Err(CredentialError::SignedOut)
    }
}

/// The key of the person for one provider, in the keychain of the system and nowhere else.
pub struct KeptKey {
    secrets: Arc<dyn SecretStore>,
    entry: &'static str,
    /// Nothing before the keychain was asked.
    known: Mutex<Option<Known>>,
    ends_with_the_app: AtomicBool,
}

/// What the keychain has, or would have if it took the key.
type Known = Option<Secret>;

impl KeptKey {
    pub fn of_anthropic(secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            secrets,
            entry: "anthropic-key",
            known: Mutex::default(),
            ends_with_the_app: AtomicBool::new(false),
        }
    }

    pub fn is_there(&self) -> Result<bool, SecretError> {
        Ok(self.known()?.is_some())
    }

    /// The keychain did not take the key.
    pub fn ends_with_the_app(&self) -> bool {
        self.ends_with_the_app.load(Ordering::Relaxed)
    }

    /// Keeps the key once the provider accepted it in `check`, and forgets it otherwise.
    pub fn begin<T, E>(&self, key: ApiKey, check: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let ApiKey(key) = key;
        *self.known.lock() = Some(Some(key.clone()));
        match check() {
            Ok(checked) => {
                let kept = self.secrets.set(self.entry, key.expose().as_bytes());
                self.ends_with_the_app
                    .store(kept.is_err(), Ordering::Relaxed);
                if let Err(error) = kept {
                    log::error!("the key for a model could not be kept: {error}");
                }
                Ok(checked)
            }
            Err(error) => {
                *self.known.lock() = Some(None);
                Err(error)
            }
        }
    }

    /// The key is out of use at once. After an error it would be there again at the next start.
    pub fn remove(&self) -> Result<(), SecretError> {
        *self.known.lock() = Some(None);
        self.secrets.delete(self.entry)
    }

    fn known(&self) -> Result<Known, SecretError> {
        let mut known = self.known.lock();
        if let Some(known) = &*known {
            return Ok(known.clone());
        }
        let kept = self.secrets.get(self.entry)?;
        let text = kept.map(|bytes| Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned()));
        let key = text.and_then(|text| ApiKey::new(&text));
        Ok(known.insert(key.map(|ApiKey(key)| key)).clone())
    }
}

impl Credential for KeptKey {
    fn token(&self) -> Result<Secret, CredentialError> {
        let known = self.known().map_err(|_| CredentialError::Unreadable)?;
        known.ok_or(CredentialError::SignedOut)
    }

    fn renew(&self, _: &Secret) -> Result<Secret, CredentialError> {
        Err(CredentialError::SignedOut)
    }
}
