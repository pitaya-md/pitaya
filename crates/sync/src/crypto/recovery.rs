use zeroize::Zeroizing;

use super::{
    CryptoError, IdentityKey, RecoveryWrappedIdentityKey, aead,
    secret::{KEY_LEN, Secret},
};
use crate::text::is_js_whitespace;

const RECOVERY_INFO: &str = "cortex/recovery/v1";
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const ENCODED_LEN: usize = (KEY_LEN * 8).div_ceil(5);
const GROUP_LEN: usize = 4;

/// The key the user writes down to recover an account without its password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryKey(Secret);

impl RecoveryKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Secret::random().map(Self)
    }

    pub fn wrap(&self, identity: &IdentityKey) -> Result<RecoveryWrappedIdentityKey, CryptoError> {
        Ok(self.wrap_with_nonce(identity, aead::random_nonce()?))
    }

    pub(crate) fn wrap_with_nonce(
        &self,
        identity: &IdentityKey,
        nonce: aead::Nonce,
    ) -> RecoveryWrappedIdentityKey {
        RecoveryWrappedIdentityKey(aead::wrap(
            &self.0.derive(&[], RECOVERY_INFO),
            nonce,
            &[],
            identity.secret(),
        ))
    }

    pub fn unwrap(&self, wrapped: &RecoveryWrappedIdentityKey) -> Result<IdentityKey, CryptoError> {
        aead::unwrap(&self.0.derive(&[], RECOVERY_INFO), wrapped.as_bytes()).map(IdentityKey::new)
    }

    #[cfg(test)]
    pub(crate) fn expose(&self) -> &[u8; KEY_LEN] {
        self.0.expose()
    }

    pub fn to_printable(&self) -> Zeroizing<String> {
        let mut printable =
            Zeroizing::new(String::with_capacity(ENCODED_LEN + ENCODED_LEN / GROUP_LEN));
        let mut buffer = 0_u32;
        let mut bits = 0;
        let mut written = 0;
        let mut push = |digit: u32| {
            if written > 0 && written % GROUP_LEN == 0 {
                printable.push('-');
            }
            printable.push(CROCKFORD[(digit & 31) as usize] as char);
            written += 1;
        };
        for &byte in self.0.expose() {
            buffer = (buffer << 8) | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                push(buffer >> bits);
            }
        }
        if bits > 0 {
            push(buffer << (5 - bits));
        }
        printable
    }

    /// Accepts any case, spacing and hyphenation, and the letters people confuse with digits.
    pub fn parse(text: &str) -> Result<Self, CryptoError> {
        Secret::fill(|bytes| {
            let mut out = bytes.iter_mut();
            let mut buffer = 0_u32;
            let mut bits = 0;
            let mut digits = 0;
            let characters = text
                .chars()
                .flat_map(char::to_uppercase)
                .filter(|&character| character != '-' && !is_js_whitespace(character));
            for character in characters {
                let digit = crockford_digit(character).ok_or(CryptoError::InvalidRecoveryKey)?;
                digits += 1;
                buffer = (buffer << 5) | digit;
                bits += 5;
                if bits >= 8 {
                    bits -= 8;
                    let byte = out.next().ok_or(CryptoError::InvalidRecoveryKey)?;
                    *byte = (buffer >> bits) as u8;
                }
            }
            if digits == ENCODED_LEN {
                Ok(())
            } else {
                Err(CryptoError::InvalidRecoveryKey)
            }
        })
        .map(Self)
    }
}

fn crockford_digit(character: char) -> Option<u32> {
    let canonical = match character {
        'I' | 'L' => '1',
        'O' => '0',
        other => other,
    };
    CROCKFORD
        .iter()
        .position(|&digit| char::from(digit) == canonical)
        .map(|index| index as u32)
}
