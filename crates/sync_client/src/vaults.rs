use serde::Serialize;
use sync::{
    CryptoError, PublicKey, Role, SealedVaultKey, TeamId, UserId, VaultId, VaultKey,
    wire::{
        EncryptionMode, Listing, PendingVaultKey, RemoteVault, VaultKeyRecord, VaultOverview,
        parse_file_list, parse_managed_vault_key, parse_pending_vault_keys, parse_template_shares,
        parse_vault, parse_vaults,
    },
};

use crate::{
    Client, Error, Method, Result,
    client::{Call, segment},
};

/// What this account can do with the content of a vault.
#[derive(Debug)]
pub enum VaultKeyAccess {
    Open(VaultKey),
    /// The vault has no key yet and no content either. Only its owner hears this and may create one.
    Unset,
    /// Another member has to share the key first.
    Waiting,
    /// The vault has content that no member can open any more. A new key would hide that.
    Lost,
}

/// A vault to create on the server.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct NewVault<'a> {
    pub id: &'a VaultId,
    pub name: &'a str,
    pub encryption_mode: EncryptionMode,
    /// Only a manager of the team can create a vault in it.
    #[serde(rename = "team_id", skip_serializing_if = "Option::is_none")]
    pub team: Option<&'a TeamId>,
}

#[derive(Serialize)]
struct SealedKey {
    encrypted_key: SealedVaultKey,
}

impl Client {
    pub fn vaults(&self) -> Result<Vec<RemoteVault>> {
        Ok(parse_vaults(
            &self.read(Call::new(Method::Get, "/vaults/v1/"))?,
        )?)
    }

    /// The same with what is in each vault, when the server can say it. It costs the server more.
    pub fn vaults_with_summary(&self) -> Result<Vec<RemoteVault>> {
        let call = Call::new(Method::Get, "/vaults/v1/?include=summary");
        Ok(parse_vaults(&self.read(call)?)?)
    }

    pub fn vault(&self, vault: &VaultId) -> Result<RemoteVault> {
        let call = Call::new(Method::Get, vault_path(vault, "/"));
        Ok(parse_vault(&self.read(call)?)?)
    }

    /// Creates a vault. One with end-to-end encryption has no key yet. The caller chooses the id, so
    /// asking again after a lost answer does not create a second vault.
    pub fn create_vault(&self, vault: &NewVault) -> Result<RemoteVault> {
        let call = Call::new(Method::Post, "/vaults/v1/").json(vault);
        let created = self.read(call);
        Ok(parse_vault(
            &created.map_err(|error| error.at_limit(Error::TooManyVaults))?,
        )?)
    }

    /// Deletes a vault with its files and their history, for every member. Only the owner can.
    pub fn delete_vault(&self, vault: &VaultId) -> Result<()> {
        self.delete_at(vault, "/")
    }

    pub fn overview(&self, vault: &VaultId) -> Result<VaultOverview> {
        let call = Call::new(Method::Get, vault_path(vault, "/overview"));
        Ok(VaultOverview::parse(&self.read(call)?)?)
    }

    pub fn vault_key(&self, vault: &VaultId) -> Result<VaultKeyAccess> {
        self.vault_key_of(&self.vault(vault)?)
    }

    /// The same for a vault that the server described just now.
    pub fn vault_key_of(&self, vault: &RemoteVault) -> Result<VaultKeyAccess> {
        if vault.encryption_mode == EncryptionMode::Managed {
            let call = Call::new(Method::Get, vault_path(&vault.id, "/keys/me"));
            let key = parse_managed_vault_key(&self.read(call)?)?;
            return Ok(VaultKeyAccess::Open(key));
        }
        let identity = self.identity()?;
        if let Some(sealed) = self.sealed_vault_key(&vault.id)? {
            match identity.open_vault_key(&sealed) {
                Ok(key) => return Ok(VaultKeyAccess::Open(key)),
                Err(error) => log::warn!("the key of vault {} does not open: {error}", vault.id),
            }
        }
        if vault.role != Role::Owner || self.is_key_with_others(vault)? {
            return Ok(VaultKeyAccess::Waiting);
        }
        Ok(match self.has_content(vault)? {
            true => VaultKeyAccess::Lost,
            false => VaultKeyAccess::Unset,
        })
    }

    /// Whether a new key would hide something. The number of bytes leaves out the templates, so a
    /// vault is empty only when the server lists nothing either.
    fn has_content(&self, vault: &RemoteVault) -> Result<bool> {
        if vault.storage_used_bytes.is_some_and(|bytes| bytes > 0) {
            return Ok(true);
        }
        let path = format!("/sync/v1/vaults/{}", segment(vault.id.as_str()));
        let files = format!("{path}/files/list?include_deleted=true&limit=1");
        let files = parse_file_list(&self.read(Call::new(Method::Get, files))?)?;
        if !files.items.is_empty() || !files.rejected.is_empty() {
            return Ok(true);
        }
        match self.read(Call::new(Method::Get, format!("{path}/templates/"))) {
            Err(Error::NotFound) => Ok(false),
            templates => {
                let templates = parse_template_shares(&templates?)?;
                Ok(!templates.items.is_empty() || !templates.rejected.is_empty())
            }
        }
    }

    fn is_key_with_others(&self, vault: &RemoteVault) -> Result<bool> {
        if vault.member_count == Some(1) {
            return Ok(false);
        }
        let own = self.account()?.map(|account| account.user_id);
        let members = self.overview(&vault.id)?.members;
        let mut others = members.items.iter();
        Ok(!members.rejected.is_empty()
            || others.any(|member| member.has_key && Some(&member.user_id) != own.as_ref()))
    }

    /// Gives a vault its first key and returns the key that the server kept, which is another
    /// device's when both did this at once.
    pub fn create_vault_key(&self, vault: &VaultId) -> Result<VaultKey> {
        self.keep_vault_key(vault, &VaultKey::generate()?)?;
        match self.vault_key(vault)? {
            VaultKeyAccess::Open(key) => Ok(key),
            _ => Err(Error::Crypto(CryptoError::Rejected)),
        }
    }

    /// The members who joined a vault and cannot open it yet.
    pub fn pending_vault_keys(&self, vault: &VaultId) -> Result<Listing<PendingVaultKey>> {
        let call = Call::new(Method::Get, vault_path(vault, "/keys/pending"));
        Ok(parse_pending_vault_keys(&self.read(call)?)?)
    }

    /// Shares the key of a vault with a member. The server names the public key, so compare its
    /// fingerprint with the member before trusting a server that someone else runs.
    pub fn grant_vault_key(
        &self,
        vault: &VaultId,
        key: &VaultKey,
        member: &UserId,
        public_key: &PublicKey,
    ) -> Result<()> {
        let path = format!("/keys/{}", segment(member.as_str()));
        self.run(
            Call::new(Method::Put, vault_path(vault, &path))
                .repeatable()
                .json(&SealedKey {
                    encrypted_key: public_key.seal_vault_key(key)?,
                }),
        )
    }

    fn sealed_vault_key(&self, vault: &VaultId) -> Result<Option<SealedVaultKey>> {
        let call = Call::new(Method::Get, vault_path(vault, "/keys/me"));
        match self.read(call) {
            Ok(json) => Ok(VaultKeyRecord::parse(&json)?.encrypted_key),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn keep_vault_key(&self, vault: &VaultId, key: &VaultKey) -> Result<()> {
        let sealed = self.identity()?.public_key().seal_vault_key(key)?;
        self.run(
            Call::new(Method::Put, vault_path(vault, "/keys/me"))
                .repeatable()
                .json(&SealedKey {
                    encrypted_key: sealed,
                }),
        )
    }
}

pub(crate) fn vault_path(vault: &VaultId, rest: &str) -> String {
    format!("/vaults/v1/{}{rest}", segment(vault.as_str()))
}
