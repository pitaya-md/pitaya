use pretty_assertions::assert_eq;
use serde::Deserialize;

use super::{base64, fixture, opens_only_intact};
use crate::{
    AccountKeys, CryptoError, EncodingError, IdentityKey, InviteKey, KdfSalt, PublicKey,
    RecoveryKey, RecoveryWrappedIdentityKey, SealedVaultKey, VaultKey, WrappedIdentityKey,
    WrappedVaultKey, is_password_long_enough,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keys {
    vault_key: String,
    account: Account,
    identity: Identity,
    recovery: Recovery,
    sealed_vault_key: Sealed,
    invite: Invite,
    notes: Vec<Note>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    password: String,
    salt: KdfSalt,
    auth_key: String,
    wrap_nonce: String,
    encrypted_private_key: WrappedIdentityKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    private_key: String,
    public_key: PublicKey,
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recovery {
    recovery_key: String,
    recovery_wrapped_private_key: RecoveryWrappedIdentityKey,
    nonce: String,
    texts: Vec<RecoveryText>,
}

#[derive(Deserialize)]
struct RecoveryText {
    text: String,
    bytes: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sealed {
    ephemeral_private_key: String,
    nonce: String,
    sealed: SealedVaultKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Invite {
    encrypted_vault_key: WrappedVaultKey,
    link_key: String,
    nonce: String,
}

#[derive(Deserialize)]
struct Note {
    nonce: String,
    content: String,
    sealed: String,
}

fn typescript() -> (Keys, VaultKey, IdentityKey) {
    let keys: Keys = fixture("typescript/keys.json");
    let vault_key = VaultKey::from_base64(&keys.vault_key).unwrap();
    let identity = IdentityKey::from_base64(&keys.identity.private_key).unwrap();
    (keys, vault_key, identity)
}

fn nonce(encoded: &str) -> [u8; 12] {
    base64(encoded).try_into().unwrap()
}

/// Reruns `open` on the blob's base64 form with flipped and missing bytes.
fn opens_only_intact_blob<B, T>(blob: &[u8], open: impl Fn(&B) -> Result<T, CryptoError>) -> T
where
    B: std::str::FromStr<Err = EncodingError>,
{
    use base64ct::{Base64, Encoding};
    opens_only_intact(blob, |bytes| match Base64::encode_string(bytes).parse() {
        Ok(blob) => open(&blob).map_err(|_| ()),
        Err(_) => Err(()),
    })
}

#[test]
fn derives_the_account_keys_the_typescript_clients_derive() {
    let (keys, _, identity) = typescript();
    let account = keys.account;

    let derived = AccountKeys::derive(&account.password, &account.salt).unwrap();

    assert_eq!(*derived.auth.to_base64url(), account.auth_key);
    assert_eq!(
        derived
            .wrap
            .wrap_with_nonce(&identity, nonce(&account.wrap_nonce)),
        account.encrypted_private_key
    );
    let opened = opens_only_intact_blob(account.encrypted_private_key.as_bytes(), |wrapped| {
        derived.wrap.unwrap(wrapped)
    });
    assert_eq!(opened, identity);
}

#[test]
fn derives_the_public_key_and_fingerprint() {
    let (keys, _, identity) = typescript();
    assert_eq!(*identity.public_key(), keys.identity.public_key);
    assert_eq!(
        identity.public_key().fingerprint().to_string(),
        keys.identity.fingerprint
    );
}

#[test]
fn seals_vault_keys_like_typescript_and_opens_them_only_for_the_recipient() {
    let (keys, vault_key, identity) = typescript();
    let sealed = keys.sealed_vault_key;
    let ephemeral = IdentityKey::from_base64(&sealed.ephemeral_private_key).unwrap();

    assert_eq!(
        identity
            .public_key()
            .seal_vault_key_with(&vault_key, &ephemeral, nonce(&sealed.nonce))
            .unwrap(),
        sealed.sealed
    );
    let opened = opens_only_intact_blob(sealed.sealed.as_bytes(), |sealed| {
        identity.open_vault_key(sealed)
    });
    assert_eq!(opened, vault_key);
    assert_eq!(
        IdentityKey::generate()
            .unwrap()
            .open_vault_key(&sealed.sealed),
        Err(CryptoError::Rejected)
    );
}

#[test]
fn refuses_public_keys_that_make_the_shared_secret_predictable() {
    let zero: PublicKey = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
        .parse()
        .unwrap();
    assert_eq!(
        zero.seal_vault_key(&VaultKey::generate().unwrap()),
        Err(CryptoError::WeakPublicKey)
    );
}

#[test]
fn reads_and_prints_recovery_keys_like_typescript() {
    let (keys, _, identity) = typescript();
    let recovery = RecoveryKey::parse(&keys.recovery.recovery_key).unwrap();

    assert_eq!(*recovery.to_printable(), keys.recovery.recovery_key);
    assert_eq!(
        recovery.wrap_with_nonce(&identity, nonce(&keys.recovery.nonce)),
        keys.recovery.recovery_wrapped_private_key
    );
    let opened = opens_only_intact_blob(
        keys.recovery.recovery_wrapped_private_key.as_bytes(),
        |wrapped| recovery.unwrap(wrapped),
    );
    assert_eq!(opened, identity);

    for RecoveryText { text, bytes } in keys.recovery.texts {
        let parsed = RecoveryKey::parse(&text).ok();
        assert_eq!(
            parsed.map(|key| key.expose().to_vec()),
            bytes.map(|bytes| base64(&bytes)),
            "{text:?}"
        );
    }
}

#[test]
fn opens_vault_keys_from_invite_links() {
    let (keys, vault_key, _) = typescript();
    let invite = InviteKey::from_base64url(&keys.invite.link_key).unwrap();
    assert_eq!(
        invite.wrap_with_nonce(&vault_key, nonce(&keys.invite.nonce)),
        keys.invite.encrypted_vault_key
    );
    let opened = opens_only_intact_blob(keys.invite.encrypted_vault_key.as_bytes(), |wrapped| {
        invite.unwrap(wrapped)
    });
    assert_eq!(opened, vault_key);
}

#[test]
fn seals_and_opens_notes_like_typescript() {
    let (keys, vault_key, _) = typescript();
    let stranger = VaultKey::generate().unwrap();
    for note in keys.notes {
        let content = base64(&note.content);
        let sealed = base64(&note.sealed);
        assert_eq!(
            vault_key.seal_with_nonce(&content, nonce(&note.nonce)),
            sealed
        );
        assert_eq!(stranger.open(&sealed), Err(CryptoError::Rejected));
        if sealed.len() < 1000 {
            assert_eq!(
                opens_only_intact(&sealed, |sealed| vault_key.open(sealed)),
                content
            );
        } else {
            assert_eq!(vault_key.open(&sealed), Ok(content));
        }
    }
}

#[test]
fn seals_the_same_note_differently_each_time() {
    let key = VaultKey::generate().unwrap();
    assert_ne!(key.seal(b"note").unwrap(), key.seal(b"note").unwrap());
}

#[test]
fn debug_output_hides_secrets() {
    let identity = IdentityKey::generate().unwrap();
    let vault_key = VaultKey::generate().unwrap();
    let recovery = RecoveryKey::generate().unwrap();
    let invite = InviteKey::generate().unwrap();

    assert_eq!(format!("{vault_key:?}"), "VaultKey([redacted])");
    assert_eq!(format!("{recovery:?}"), "RecoveryKey([redacted])");
    assert_eq!(format!("{invite:?}"), "InviteKey([redacted])");
    assert!(format!("{identity:?}").contains("secret: [redacted]"));
}

#[test]
fn refuses_malformed_encodings() {
    let too_short = Err(EncodingError::Length { expected: 32 });
    assert_eq!(VaultKey::from_base64("AAAA"), too_short);
    assert_eq!(
        VaultKey::from_base64("not base64!"),
        Err(EncodingError::Base64)
    );
    let url_alphabet = "__________________________________________8=";
    assert_eq!(
        VaultKey::from_base64(url_alphabet),
        Err(EncodingError::Base64)
    );
}

#[test]
fn counts_password_length_in_utf16_units() {
    assert!(!is_password_long_enough("1234567"));
    assert!(is_password_long_enough("12345678"));
    assert!(is_password_long_enough("🔋🔋🔋🔋"));
}
