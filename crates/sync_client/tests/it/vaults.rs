use pretty_assertions::assert_eq;
use secrets::Secret;
use sync::{
    InviteKey, Role, VaultId,
    wire::{EncryptionMode, RemoteVault},
};
use sync_client::{Error, InviteLink, InviteSecrets, NewInvite, NewVault, VaultKeyAccess};

use crate::setup::{EMAIL, PASSWORD, Setup, new_files, new_vault, password};

#[test]
fn an_invited_member_waits_until_someone_shares_the_key() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let member = setup.device();
    member
        .register("eve@example.org", &password(PASSWORD), "Eve")
        .unwrap();
    setup.server.invite(&vault, "eve@example.org", "editor", "");

    let invites = member.invites().unwrap();
    assert_eq!(invites[0].vault_name, "Notes");
    member.accept_invite(&invites[0].id).unwrap();
    assert!(matches!(
        member.vault_key(&vault).unwrap(),
        VaultKeyAccess::Waiting
    ));

    let pending = owner.pending_vault_keys(&vault).unwrap().items;
    let public_key = pending[0].public_key.unwrap();
    owner
        .grant_vault_key(&vault, &key, &pending[0].user_id, &public_key)
        .unwrap();
    let VaultKeyAccess::Open(opened) = member.vault_key(&vault).unwrap() else {
        panic!("the vault is closed");
    };
    assert_eq!(opened, key);
    assert!(owner.pending_vault_keys(&vault).unwrap().items.is_empty());
}

#[test]
fn an_invitation_link_brings_the_key() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let (vault, key) = new_vault(&owner);
    let link_key = InviteKey::generate().unwrap();
    let wrapped = link_key.wrap(&key).unwrap().to_string();
    let (_, token) = setup.server.invite(&vault, "", "viewer", &wrapped);
    let member = setup.device();
    member
        .register("eve@example.org", &password(PASSWORD), "Eve")
        .unwrap();
    let link = InviteSecrets {
        token: Secret::new(token),
        key: Some(link_key),
    };
    let preview = member.preview_invite(&link.token).unwrap();
    assert_eq!(preview.vault_name, "Notes");
    let joined = member.accept_invite_link(&link).unwrap();
    assert!(matches!(joined.key, Some(Ok(()))));
    assert!(matches!(
        member.vault_key(&vault).unwrap(),
        VaultKeyAccess::Open(opened) if opened == key
    ));
    assert!(matches!(
        member.accept_invite_link(&link),
        Err(Error::Rejected(_))
    ));
}

#[test]
fn a_vault_of_the_server_opens_for_every_member() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let vault = VaultId::new("managed");
    let created = owner
        .create_vault(&NewVault {
            id: &vault,
            name: "Notes",
            encryption_mode: EncryptionMode::Managed,
            team: None,
        })
        .unwrap();
    assert_eq!(created.encryption_mode, EncryptionMode::Managed);
    let VaultKeyAccess::Open(key) = owner.vault_key_of(&created).unwrap() else {
        panic!("the vault is closed");
    };
    let invite = NewInvite {
        id: "invite".to_owned(),
        email: "eve@example.org".to_owned(),
        role: Role::Editor,
        grants: Vec::new(),
    };
    let invite = owner.invite(&vault, &key, &invite).unwrap();
    let link = invite.link.unwrap();
    assert!(!link.expose().contains('#'));

    let member = setup.device();
    member
        .register("eve@example.org", &password(PASSWORD), "Eve")
        .unwrap();
    let link: InviteLink = link.expose().parse().unwrap();
    member.accept_invite_link(&link.secrets).unwrap();
    assert!(matches!(
        member.vault_key(&vault).unwrap(),
        VaultKeyAccess::Open(opened) if opened == key
    ));
}

#[test]
fn a_vault_with_notes_and_without_a_key_gets_no_new_one() {
    let setup = Setup::new();
    let (owner, _) = setup.registered();
    let files = new_files(&owner);
    files
        .upload(&"note.md".parse().unwrap(), b"text", None)
        .unwrap();
    let token = Secret::new(EMAIL.to_owned());
    owner
        .reset_password(&token, &password("a new password"), None)
        .unwrap();
    owner.sign_in(EMAIL, &password("a new password")).unwrap();
    let vault = owner.vault(files.vault()).unwrap();
    assert!(vault.storage_used_bytes.unwrap() > 0);
    for storage_used_bytes in [vault.storage_used_bytes, Some(0), None] {
        let vault = RemoteVault {
            storage_used_bytes,
            ..vault.clone()
        };
        let access = owner.vault_key_of(&vault).unwrap();
        assert!(
            matches!(access, VaultKeyAccess::Lost),
            "{storage_used_bytes:?}"
        );
    }
}
