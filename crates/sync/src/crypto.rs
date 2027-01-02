mod account;
pub(crate) mod aead;
mod blob;
mod identity;
mod recovery;
pub(crate) mod secret;
mod vault_key;

pub use account::{AccountKeys, AuthKey, MIN_PASSWORD_LENGTH, WrapKey, is_password_long_enough};
pub(crate) use account::{ITERATIONS, MEMORY_KIB, PARALLELISM};
pub use blob::{
    EncodingError, KdfSalt, PublicKey, RecoveryWrappedIdentityKey, SealedVaultKey,
    WrappedIdentityKey, WrappedShareKey, WrappedVaultKey,
};
pub use identity::{Fingerprint, IdentityKey};
pub use recovery::RecoveryKey;
pub use vault_key::{InviteKey, ShareKey, VaultKey};

use language::tr;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CryptoError {
    #[error("{}", tr!("the data was changed or sealed with another key"))]
    Rejected,
    #[error("the sealed data is too short or has an unknown version")]
    UnsupportedFormat,
    #[error("the public key is not usable for key agreement")]
    WeakPublicKey,
    #[error("{}", tr!("the recovery key is not valid"))]
    InvalidRecoveryKey,
    #[error("the salt is too short")]
    InvalidSalt,
    #[error("{}", tr!("not enough memory to derive the key"))]
    OutOfMemory,
    #[error("{}", tr!("the operating system did not provide random bytes"))]
    Randomness,
}
