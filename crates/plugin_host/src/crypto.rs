//! The arithmetic under `crypto.subtle` and Node's `crypto`. Keys belong to the plugin, and nothing
//! here reaches outside its runtime, so it needs no permission.

use aes::{Aes128, Aes192, Aes256};
use aes_gcm::{
    AesGcm,
    aead::{Aead, Payload, consts::U12, consts::U16},
};
use cbc::cipher::{
    BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, StreamCipher, block_padding::Pkcs7,
};
use ctr::{Ctr32BE, Ctr64BE, Ctr128BE};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use serde::Deserialize;
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};
use thiserror::Error;

/// A plugin that asks for more would hold its thread for longer than a turn may take.
const MAX_ROUNDS: u64 = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub(crate) enum CryptoError {
    #[error("the lengths do not fit the data")]
    Lengths,
    #[error("the length of the key does not fit the algorithm")]
    Key,
    #[error("this length of the initialization vector or the counter is not supported")]
    Vector,
    #[error("more than {MAX_ROUNDS} rounds are not allowed")]
    Rounds,
    #[error("the derived key would be too long")]
    DerivedLength,
    #[error("the data is not what the key encrypted")]
    Decrypt,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Hash {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Cipher {
    Cbc,
    /// `counter` is how many of the vector's last bits count.
    Ctr {
        counter: u8,
    },
    /// The tag of 16 bytes follows the encrypted text.
    Gcm,
}

/// Lengths are those of the parts in the body. The last part is what remains.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub(crate) enum Operation {
    Digest {
        hash: Hash,
    },
    /// The key, then the message.
    Hmac {
        hash: Hash,
        key: usize,
    },
    /// The salt, then the password.
    Pbkdf2 {
        hash: Hash,
        salt: usize,
        iterations: u32,
        length: usize,
    },
    /// The salt, the info, then the key.
    Hkdf {
        hash: Hash,
        salt: usize,
        info: usize,
        length: usize,
    },
    /// The key, the vector, the additional data, then the text.
    Aes {
        cipher: Cipher,
        encrypt: bool,
        key: usize,
        vector: usize,
        additional: usize,
    },
}

/// Runs `$body` with `$name` as the hash's type.
macro_rules! with_hash {
    ($hash:expr, $name:ident => $body:expr) => {
        match $hash {
            Hash::Md5 => {
                type $name = Md5;
                $body
            }
            Hash::Sha1 => {
                type $name = Sha1;
                $body
            }
            Hash::Sha224 => {
                type $name = Sha224;
                $body
            }
            Hash::Sha256 => {
                type $name = Sha256;
                $body
            }
            Hash::Sha384 => {
                type $name = Sha384;
                $body
            }
            Hash::Sha512 => {
                type $name = Sha512;
                $body
            }
        }
    };
}

/// Runs `$body` with `$name` as the block cipher for a key of this length.
macro_rules! with_aes {
    ($key:expr, $name:ident => $body:expr) => {
        match $key.len() {
            16 => {
                type $name = Aes128;
                $body
            }
            24 => {
                type $name = Aes192;
                $body
            }
            32 => {
                type $name = Aes256;
                $body
            }
            _ => Err(CryptoError::Key),
        }
    };
}

fn split(data: &[u8], length: usize) -> Result<(&[u8], &[u8]), CryptoError> {
    data.split_at_checked(length).ok_or(CryptoError::Lengths)
}

pub(crate) fn run(operation: &Operation, body: &[u8]) -> Result<Vec<u8>, CryptoError> {
    match *operation {
        Operation::Digest { hash } => Ok(with_hash!(hash, D => D::digest(body).to_vec())),
        Operation::Hmac { hash, key } => {
            let (key, message) = split(body, key)?;
            with_hash!(hash, D => {
                let mut mac = Hmac::<D>::new_from_slice(key).map_err(|_| CryptoError::Key)?;
                mac.update(message);
                Ok(mac.finalize().into_bytes().to_vec())
            })
        }
        Operation::Pbkdf2 {
            hash,
            salt,
            iterations,
            length,
        } => {
            let (salt, password) = split(body, salt)?;
            with_hash!(hash, D => {
                let blocks = length.div_ceil(<D as Digest>::output_size()) as u64;
                if iterations == 0 || blocks.saturating_mul(iterations.into()) > MAX_ROUNDS {
                    return Err(CryptoError::Rounds);
                }
                let mut derived = vec![0; length];
                pbkdf2::pbkdf2_hmac::<D>(password, salt, iterations, &mut derived);
                Ok(derived)
            })
        }
        Operation::Hkdf {
            hash,
            salt,
            info,
            length,
        } => {
            let (salt, rest) = split(body, salt)?;
            let (info, key) = split(rest, info)?;
            with_hash!(hash, D => {
                if length > 255 * <D as Digest>::output_size() {
                    return Err(CryptoError::DerivedLength);
                }
                let mut derived = vec![0; length];
                Hkdf::<D>::new(Some(salt), key)
                    .expand(info, &mut derived)
                    .map_err(|_| CryptoError::DerivedLength)?;
                Ok(derived)
            })
        }
        Operation::Aes {
            cipher,
            encrypt,
            key,
            vector,
            additional,
        } => {
            let (key, rest) = split(body, key)?;
            let (vector, rest) = split(rest, vector)?;
            let (additional, text) = split(rest, additional)?;
            match cipher {
                Cipher::Cbc => with_aes!(key, C => cbc::<C>(key, vector, text, encrypt)),
                Cipher::Ctr { counter } => with_aes!(key, C => match counter {
                    32 => stream::<Ctr32BE<C>>(key, vector, text),
                    64 => stream::<Ctr64BE<C>>(key, vector, text),
                    128 => stream::<Ctr128BE<C>>(key, vector, text),
                    _ => Err(CryptoError::Vector),
                }),
                Cipher::Gcm => with_aes!(key, C => {
                    let text = Payload { msg: text, aad: additional };
                    match vector.len() {
                        12 => seal::<AesGcm<C, U12>>(key, vector, text, encrypt),
                        16 => seal::<AesGcm<C, U16>>(key, vector, text, encrypt),
                        _ => Err(CryptoError::Vector),
                    }
                }),
            }
        }
    }
}

fn cbc<C>(key: &[u8], vector: &[u8], text: &[u8], encrypt: bool) -> Result<Vec<u8>, CryptoError>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::BlockCipherDecrypt + KeyInit,
    cbc::Encryptor<C>: KeyIvInit + BlockModeEncrypt,
    cbc::Decryptor<C>: KeyIvInit + BlockModeDecrypt,
{
    if encrypt {
        let cipher = cbc::Encryptor::<C>::new_from_slices(key, vector);
        let cipher = cipher.map_err(|_| CryptoError::Vector)?;
        Ok(cipher.encrypt_padded_vec::<Pkcs7>(text))
    } else {
        let cipher = cbc::Decryptor::<C>::new_from_slices(key, vector);
        let cipher = cipher.map_err(|_| CryptoError::Vector)?;
        let text = cipher.decrypt_padded_vec::<Pkcs7>(text);
        text.map_err(|_| CryptoError::Decrypt)
    }
}

fn stream<C: KeyIvInit + StreamCipher>(
    key: &[u8],
    vector: &[u8],
    text: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let mut cipher = C::new_from_slices(key, vector).map_err(|_| CryptoError::Vector)?;
    let mut text = text.to_vec();
    let applied = cipher.try_apply_keystream(&mut text);
    applied.map_err(|_| CryptoError::Lengths)?;
    Ok(text)
}

fn seal<C: KeyInit + Aead>(
    key: &[u8],
    vector: &[u8],
    text: Payload<'_, '_>,
    encrypt: bool,
) -> Result<Vec<u8>, CryptoError> {
    let cipher = C::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    let vector = vector.try_into().map_err(|_| CryptoError::Vector)?;
    if encrypt {
        cipher.encrypt(vector, text)
    } else {
        cipher.decrypt(vector, text)
    }
    .map_err(|_| CryptoError::Decrypt)
}
