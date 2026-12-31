use std::fmt;

use sha2::{Digest, Sha256};
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use super::{
    CryptoError, EncodingError, PublicKey, SealedVaultKey, VaultKey, aead,
    secret::{KEY_LEN, Secret},
};

const SEAL_INFO: &str = "cortex/vek-seal/v1";
const SEALED_KEY_VERSION: u8 = 1;

/// The X25519 key pair that belongs to one account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityKey {
    secret: Secret,
    public: PublicKey,
}

impl IdentityKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Secret::random().map(Self::new)
    }

    pub(crate) fn new(secret: Secret) -> Self {
        let public = x25519_dalek::PublicKey::from(&StaticSecret::from(*secret.expose()));
        Self {
            secret,
            public: PublicKey(public.to_bytes()),
        }
    }

    pub fn from_base64(encoded: &str) -> Result<Self, EncodingError> {
        Secret::from_base64::<base64ct::Base64>(encoded).map(Self::new)
    }

    pub fn to_base64(&self) -> Zeroizing<String> {
        self.secret.to_base64()
    }

    pub fn public_key(&self) -> &PublicKey {
        &self.public
    }

    pub(crate) fn secret(&self) -> &Secret {
        &self.secret
    }

    pub fn open_vault_key(&self, sealed: &SealedVaultKey) -> Result<VaultKey, CryptoError> {
        let [version, rest @ ..] = sealed.as_bytes();
        let Some((ephemeral, wrapped)) = rest.split_first_chunk::<KEY_LEN>() else {
            return Err(CryptoError::UnsupportedFormat);
        };
        if *version != SEALED_KEY_VERSION {
            return Err(CryptoError::UnsupportedFormat);
        }
        let ephemeral = PublicKey(*ephemeral);
        let key = seal_key(&self.agree(&ephemeral)?, &ephemeral, &self.public);
        aead::unwrap(&key, wrapped).map(VaultKey::new)
    }

    fn agree(&self, peer: &PublicKey) -> Result<Secret, CryptoError> {
        let shared = StaticSecret::from(*self.secret.expose())
            .diffie_hellman(&x25519_dalek::PublicKey::from(*peer.as_bytes()));
        if !shared.was_contributory() {
            return Err(CryptoError::WeakPublicKey);
        }
        Secret::fill(|bytes| {
            bytes.copy_from_slice(shared.as_bytes());
            Ok(())
        })
    }
}

impl PublicKey {
    pub fn seal_vault_key(&self, key: &VaultKey) -> Result<SealedVaultKey, CryptoError> {
        self.seal_vault_key_with(key, &IdentityKey::generate()?, aead::random_nonce()?)
    }

    pub(crate) fn seal_vault_key_with(
        &self,
        key: &VaultKey,
        ephemeral: &IdentityKey,
        nonce: aead::Nonce,
    ) -> Result<SealedVaultKey, CryptoError> {
        let sealing_key = seal_key(&ephemeral.agree(self)?, &ephemeral.public, self);
        let mut prefix = [SEALED_KEY_VERSION; 1 + KEY_LEN];
        prefix[1..].copy_from_slice(ephemeral.public.as_bytes());
        Ok(SealedVaultKey(aead::wrap(
            &sealing_key,
            nonce,
            &prefix,
            key.secret(),
        )))
    }

    pub fn fingerprint(&self) -> Fingerprint {
        let digest = Sha256::digest(self.as_bytes());
        let mut bytes = [0; 12];
        bytes.copy_from_slice(&digest[..12]);
        Fingerprint(bytes)
    }
}

fn seal_key(shared: &Secret, ephemeral: &PublicKey, recipient: &PublicKey) -> Secret {
    let mut salt = [0; 2 * KEY_LEN];
    salt[..KEY_LEN].copy_from_slice(ephemeral.as_bytes());
    salt[KEY_LEN..].copy_from_slice(recipient.as_bytes());
    shared.derive(&salt, SEAL_INFO)
}

/// What two people compare to check that they hold the same public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 12]);

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, [high, low]) in self.0.as_chunks().0.iter().enumerate() {
            let separator = if index == 0 { "" } else { " " };
            write!(formatter, "{separator}{high:02X}{low:02X}")?;
        }
        Ok(())
    }
}
