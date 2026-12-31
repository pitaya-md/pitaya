use base64ct::Base64UrlUnpadded;
use zeroize::Zeroizing;

use super::{CryptoError, EncodingError, WrappedShareKey, WrappedVaultKey, aead, secret::Secret};

/// The key that encrypts every note of one vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultKey(Secret);

impl VaultKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Secret::random().map(Self)
    }

    pub(crate) fn new(secret: Secret) -> Self {
        Self(secret)
    }

    pub(crate) fn secret(&self) -> &Secret {
        &self.0
    }

    pub fn from_base64(encoded: &str) -> Result<Self, EncodingError> {
        Secret::from_base64::<base64ct::Base64>(encoded).map(Self)
    }

    pub fn to_base64(&self) -> Zeroizing<String> {
        self.0.to_base64()
    }

    pub fn seal(&self, content: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Ok(self.seal_with_nonce(content, aead::random_nonce()?))
    }

    pub(crate) fn seal_with_nonce(&self, content: &[u8], nonce: aead::Nonce) -> Vec<u8> {
        aead::seal(&self.0, nonce, &[], &[], content)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
        aead::open(&self.0, &[], sealed)
    }
}

/// The key in the `#k=` fragment of an invite link. It never reaches the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteKey(Secret);

impl InviteKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Secret::random().map(Self)
    }

    pub fn from_base64url(encoded: &str) -> Result<Self, EncodingError> {
        Secret::from_base64::<Base64UrlUnpadded>(encoded).map(Self)
    }

    pub fn to_base64url(&self) -> Zeroizing<String> {
        self.0.encode::<Base64UrlUnpadded>()
    }

    pub fn wrap(&self, key: &VaultKey) -> Result<WrappedVaultKey, CryptoError> {
        Ok(self.wrap_with_nonce(key, aead::random_nonce()?))
    }

    pub(crate) fn wrap_with_nonce(&self, key: &VaultKey, nonce: aead::Nonce) -> WrappedVaultKey {
        WrappedVaultKey(aead::wrap(&self.0, nonce, &[], key.secret()))
    }

    pub fn unwrap(&self, wrapped: &WrappedVaultKey) -> Result<VaultKey, CryptoError> {
        aead::unwrap(&self.0, wrapped.as_bytes()).map(VaultKey)
    }
}

/// The key in the `#k=` fragment of a public link. The server keeps it encrypted with the key of the
/// vault, so every member can read the link again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareKey(Secret);

impl ShareKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Secret::random().map(Self)
    }

    pub fn from_base64url(encoded: &str) -> Result<Self, EncodingError> {
        Secret::from_base64::<Base64UrlUnpadded>(encoded).map(Self)
    }

    pub fn to_base64url(&self) -> Zeroizing<String> {
        self.0.encode::<Base64UrlUnpadded>()
    }

    pub fn wrap(&self, key: &VaultKey) -> Result<WrappedShareKey, CryptoError> {
        let nonce = aead::random_nonce()?;
        Ok(WrappedShareKey(aead::wrap(&key.0, nonce, &[], &self.0)))
    }

    pub fn unwrap(wrapped: &WrappedShareKey, key: &VaultKey) -> Result<Self, CryptoError> {
        aead::unwrap(&key.0, wrapped.as_bytes()).map(Self)
    }

    pub fn seal(&self, content: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Ok(aead::seal(
            &self.0,
            aead::random_nonce()?,
            &[],
            &[],
            content,
        ))
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
        aead::open(&self.0, &[], sealed)
    }
}
