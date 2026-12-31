use argon2::{Algorithm, Argon2, Params, Version};
use base64ct::Base64UrlUnpadded;
use zeroize::Zeroizing;

use super::{
    CryptoError, IdentityKey, KdfSalt, WrappedIdentityKey, aead,
    secret::{KEY_LEN, Secret},
};

const AUTH_INFO: &str = "cortex/auth/v1";
const WRAP_INFO: &str = "cortex/wrap/v1";

pub(crate) const MEMORY_KIB: u32 = 65536;
pub(crate) const ITERATIONS: u32 = 3;
pub(crate) const PARALLELISM: u32 = 1;
const PARAMS: Params = argon2_params(MEMORY_KIB, ITERATIONS);

pub const MIN_PASSWORD_LENGTH: usize = 8;

/// Counts UTF-16 code units, as the TypeScript clients do.
pub fn is_password_long_enough(password: &str) -> bool {
    password
        .encode_utf16()
        .nth(MIN_PASSWORD_LENGTH - 1)
        .is_some()
}

/// Proves the password to the server without revealing it or the [`WrapKey`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthKey(Secret);

impl AuthKey {
    pub fn to_base64url(&self) -> Zeroizing<String> {
        self.0.encode::<Base64UrlUnpadded>()
    }
}

/// Encrypts the identity key stored on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrapKey(Secret);

impl WrapKey {
    pub fn wrap(&self, identity: &IdentityKey) -> Result<WrappedIdentityKey, CryptoError> {
        Ok(self.wrap_with_nonce(identity, aead::random_nonce()?))
    }

    pub(crate) fn wrap_with_nonce(
        &self,
        identity: &IdentityKey,
        nonce: aead::Nonce,
    ) -> WrappedIdentityKey {
        WrappedIdentityKey(aead::wrap(&self.0, nonce, &[], identity.secret()))
    }

    pub fn unwrap(&self, wrapped: &WrappedIdentityKey) -> Result<IdentityKey, CryptoError> {
        aead::unwrap(&self.0, wrapped.as_bytes()).map(IdentityKey::new)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountKeys {
    pub auth: AuthKey,
    pub wrap: WrapKey,
}

impl AccountKeys {
    /// Takes about 64 MiB and a noticeable fraction of a second. Never call it on the UI thread.
    pub fn derive(password: &str, salt: &KdfSalt) -> Result<Self, CryptoError> {
        let master = argon2id(password, salt.as_bytes(), PARAMS)?;
        Ok(Self {
            auth: AuthKey(master.derive(&[], AUTH_INFO)),
            wrap: WrapKey(master.derive(&[], WRAP_INFO)),
        })
    }
}

impl KdfSalt {
    pub fn generate() -> Result<Self, CryptoError> {
        let mut salt = Self([0; 16]);
        getrandom::fill(&mut salt.0).map_err(|_| CryptoError::Randomness)?;
        Ok(salt)
    }
}

pub(crate) const fn argon2_params(memory_kib: u32, iterations: u32) -> Params {
    match Params::new(memory_kib, iterations, PARALLELISM, Some(KEY_LEN)) {
        Ok(params) => params,
        Err(_) => panic!("invalid Argon2id parameters"),
    }
}

pub(crate) fn argon2id(password: &str, salt: &[u8], params: Params) -> Result<Secret, CryptoError> {
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    Secret::fill(|key| {
        argon2
            .hash_password_into(password.as_bytes(), salt, key)
            .map_err(|error| match error {
                argon2::Error::OutOfMemory => CryptoError::OutOfMemory,
                _ => CryptoError::InvalidSalt,
            })
    })
}
