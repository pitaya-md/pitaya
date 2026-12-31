use aes_gcm::{Aes256Gcm, KeyInit, aead::AeadInOut};

use super::{
    CryptoError,
    secret::{KEY_LEN, Secret},
};

pub(crate) const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
pub(crate) const OVERHEAD: usize = NONCE_LEN + TAG_LEN;

pub(crate) type Nonce = [u8; NONCE_LEN];

pub(crate) fn random_nonce() -> Result<Nonce, CryptoError> {
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| CryptoError::Randomness)?;
    Ok(nonce)
}

/// Writes `prefix || nonce || ciphertext || tag`.
pub(crate) fn seal(
    key: &Secret,
    nonce: Nonce,
    aad: &[u8],
    prefix: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let mut sealed = Vec::with_capacity(prefix.len() + OVERHEAD + plaintext.len());
    sealed.extend_from_slice(prefix);
    sealed.extend_from_slice(&nonce);
    let body = sealed.len();
    sealed.extend_from_slice(plaintext);
    let tag = Aes256Gcm::new(key.expose().into())
        .encrypt_inout_detached(&nonce.into(), aad, (&mut sealed[body..]).into())
        .expect("a buffer in memory is below the 64 GiB limit of AES-GCM");
    sealed.extend_from_slice(&tag);
    sealed
}

pub(crate) fn open(key: &Secret, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let (nonce, ciphertext, tag) = split(sealed)?;
    let mut plaintext = ciphertext.to_vec();
    decrypt(key, nonce, aad, &mut plaintext, tag)?;
    Ok(plaintext)
}

pub(crate) fn wrap<const LEN: usize>(
    key: &Secret,
    nonce: Nonce,
    prefix: &[u8],
    inner: &Secret,
) -> [u8; LEN] {
    seal(key, nonce, &[], prefix, inner.expose())
        .try_into()
        .expect("a wrapped key has a fixed length")
}

pub(crate) fn unwrap(key: &Secret, wrapped: &[u8]) -> Result<Secret, CryptoError> {
    let (nonce, ciphertext, tag) = split(wrapped)?;
    let ciphertext: &[u8; KEY_LEN] = ciphertext
        .try_into()
        .map_err(|_| CryptoError::UnsupportedFormat)?;
    Secret::fill(|plaintext| {
        plaintext.copy_from_slice(ciphertext);
        decrypt(key, nonce, &[], plaintext, tag)
    })
}

fn split(sealed: &[u8]) -> Result<(&Nonce, &[u8], &[u8; TAG_LEN]), CryptoError> {
    let (nonce, rest) = sealed
        .split_first_chunk()
        .ok_or(CryptoError::UnsupportedFormat)?;
    let (ciphertext, tag) = rest
        .split_last_chunk()
        .ok_or(CryptoError::UnsupportedFormat)?;
    Ok((nonce, ciphertext, tag))
}

fn decrypt(
    key: &Secret,
    nonce: &Nonce,
    aad: &[u8],
    buffer: &mut [u8],
    tag: &[u8; TAG_LEN],
) -> Result<(), CryptoError> {
    Aes256Gcm::new(key.expose().into())
        .decrypt_inout_detached(nonce.into(), aad, buffer.into(), tag.into())
        .map_err(|_| CryptoError::Rejected)
}
