use std::{fmt, str::FromStr};

use base64ct::{Base64, Encoding};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

use super::{aead, secret::KEY_LEN};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EncodingError {
    #[error("the value is not valid base64")]
    Base64,
    #[error("the decoded value does not have {expected} bytes")]
    Length { expected: usize },
}

pub(crate) fn decode_exact<C: Encoding>(
    encoded: &str,
    out: &mut [u8],
) -> Result<(), EncodingError> {
    let expected = out.len();
    let decoded = C::decode(encoded, out).map_err(|error| match error {
        base64ct::Error::InvalidEncoding => EncodingError::Base64,
        base64ct::Error::InvalidLength => EncodingError::Length { expected },
    })?;
    if decoded.len() != expected {
        return Err(EncodingError::Length { expected });
    }
    Ok(())
}

macro_rules! base64_blob {
    ($(#[$meta:meta])* $name:ident, $len:expr) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(pub(crate) [u8; $len]);

        impl $name {
            pub fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = EncodingError;

            fn from_str(encoded: &str) -> Result<Self, Self::Err> {
                let mut bytes = [0; $len];
                decode_exact::<Base64>(encoded, &mut bytes)?;
                Ok(Self(bytes))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&Base64::encode_string(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, concat!(stringify!($name), "({})"), self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(de::Error::custom)
            }
        }
    };
}

const WRAPPED_KEY_LEN: usize = aead::OVERHEAD + KEY_LEN;

base64_blob!(PublicKey, KEY_LEN);
base64_blob!(KdfSalt, 16);
base64_blob!(
    /// A vault key sealed to one member's [`PublicKey`].
    SealedVaultKey,
    1 + KEY_LEN + WRAPPED_KEY_LEN
);
base64_blob!(
    /// An identity key encrypted with the [`WrapKey`](super::WrapKey) of the account password.
    WrappedIdentityKey,
    WRAPPED_KEY_LEN
);
base64_blob!(
    /// An identity key encrypted with a [`RecoveryKey`](super::RecoveryKey).
    RecoveryWrappedIdentityKey,
    WRAPPED_KEY_LEN
);
base64_blob!(
    /// A vault key encrypted with an [`InviteKey`](super::InviteKey).
    WrappedVaultKey,
    WRAPPED_KEY_LEN
);
base64_blob!(
    /// A [`ShareKey`](super::ShareKey) encrypted with the key of its vault.
    WrappedShareKey,
    WRAPPED_KEY_LEN
);
