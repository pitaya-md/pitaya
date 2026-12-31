use std::fmt;

use base64ct::{Base64, Encoding};
use hkdf::Hkdf;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use super::{CryptoError, EncodingError};

pub(crate) const KEY_LEN: usize = 32;

/// Boxed so that moving a key never leaves a copy of it behind on the stack.
#[derive(Clone)]
pub(crate) struct Secret(Box<[u8; KEY_LEN]>);

impl Secret {
    pub(crate) fn fill<E>(
        fill: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut secret = Self(Box::new([0; KEY_LEN]));
        fill(&mut secret.0)?;
        Ok(secret)
    }

    pub(crate) fn random() -> Result<Self, CryptoError> {
        Self::fill(|bytes| getrandom::fill(bytes).map_err(|_| CryptoError::Randomness))
    }

    pub(crate) fn from_base64<C: Encoding>(encoded: &str) -> Result<Self, EncodingError> {
        Self::fill(|bytes| super::blob::decode_exact::<C>(encoded, bytes))
    }

    pub(crate) fn to_base64(&self) -> Zeroizing<String> {
        self.encode::<Base64>()
    }

    pub(crate) fn encode<C: Encoding>(&self) -> Zeroizing<String> {
        Zeroizing::new(C::encode_string(&*self.0))
    }

    pub(crate) fn derive(&self, salt: &[u8], info: &str) -> Self {
        let mut okm = Self(Box::new([0; KEY_LEN]));
        Hkdf::<Sha256>::new(Some(salt), &*self.0)
            .expand(info.as_bytes(), &mut *okm.0)
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        okm
    }

    pub(crate) fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&*other.0).into()
    }
}

impl Eq for Secret {}
