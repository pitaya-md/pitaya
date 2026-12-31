//! Writes `fixtures/sync/rust.json`, which the TypeScript tests open. Every key and nonce is new
//! on each run.

use std::{error::Error, fs, path::Path};

use base64ct::{Base64, Encoding};
use serde_json::json;
use sync::{
    AccountKeys, IdentityKey, InviteKey, KdfSalt, RecoveryKey, VaultId, VaultKey, collab::CollabKey,
};

fn main() -> Result<(), Box<dyn Error>> {
    let password = "contraseña generated 🔋";
    let salt = KdfSalt::generate()?;
    let account = AccountKeys::derive(password, &salt)?;
    let identity = IdentityKey::generate()?;
    let recovery = RecoveryKey::generate()?;
    let vault_key = VaultKey::generate()?;
    let invite = InviteKey::generate()?;
    let vault_id = VaultId::new("6a0c3f0e-91b7-4f0e-8f0a-2f1f4f6b7c11");
    let note = "# Nota\n\nconteúdo secreto 🔋\n".as_bytes();
    let update = b"yjs update";

    let fixture = json!({
        "password": password,
        "kdfSalt": salt,
        "authKey": *account.auth.to_base64url(),
        "privateKey": *identity.to_base64(),
        "publicKey": identity.public_key(),
        "fingerprint": identity.public_key().fingerprint().to_string(),
        "encryptedPrivateKey": account.wrap.wrap(&identity)?,
        "recoveryKey": *recovery.to_printable(),
        "recoveryWrappedPrivateKey": recovery.wrap(&identity)?,
        "vaultKey": *vault_key.to_base64(),
        "sealedVaultKey": identity.public_key().seal_vault_key(&vault_key)?,
        "linkKey": *invite.to_base64url(),
        "encryptedVaultKey": invite.wrap(&vault_key)?,
        "note": Base64::encode_string(note),
        "sealedNote": Base64::encode_string(&vault_key.seal(note)?),
        "vaultId": vault_id,
        "collabPayload": Base64::encode_string(update),
        "collabEnvelope": Base64::encode_string(
            &CollabKey::derive(&vault_key).seal(&vault_id, update)?,
        ),
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sync/rust.json");
    fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(&fixture)?),
    )?;
    Ok(())
}
