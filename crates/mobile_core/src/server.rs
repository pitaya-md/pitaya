use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool};

use secrets::Secret;
use sync::{
    Grant, Role, VaultId,
    wire::{Capabilities, EncryptionMode, RemoteVault},
};
use sync_client::{
    BrowserPage, BrowserSignIn, Client, ClientOptions, DeviceInfo, Error, HttpTransport,
    InviteSecrets, NewInvite, NewVault, SystemClock, Transport, VaultKeyAccess,
};
use url::Url;

use crate::{
    CoreError,
    phone_keychain::{PhoneKeychain, PhoneSecrets},
};

const USER_AGENT: &str = concat!("Pitaya/", env!("CARGO_PKG_VERSION"), " (mobile)");

/// The account that is signed in on this phone.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Account {
    pub user_id: String,
    pub email: String,
    pub display_name: Option<String>,
    /// Without them a private vault stays closed until the person enters the password.
    pub has_keys: bool,
}

impl From<sync_client::Account> for Account {
    fn from(account: sync_client::Account) -> Self {
        Self {
            has_keys: account.has_keys(),
            user_id: account.user_id.as_str().to_owned(),
            email: account.email,
            display_name: account.display_name,
        }
    }
}

/// Who can read the content of a vault. It never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Protection {
    /// The members and the server.
    Standard,
    /// Only the members.
    Private,
}

impl From<EncryptionMode> for Protection {
    fn from(mode: EncryptionMode) -> Self {
        match mode {
            EncryptionMode::Managed => Self::Standard,
            EncryptionMode::EndToEnd => Self::Private,
        }
    }
}

impl From<Protection> for EncryptionMode {
    fn from(protection: Protection) -> Self {
        match protection {
            Protection::Standard => Self::Managed,
            Protection::Private => Self::EndToEnd,
        }
    }
}

/// A vault on the server that the account is a member of.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ServerVault {
    pub id: String,
    pub name: String,
    /// As the server calls it, such as `owner`.
    pub role: String,
    pub protection: Protection,
    pub access: VaultAccess,
    pub team_id: Option<String>,
    pub member_count: Option<u32>,
    pub note_count: Option<u32>,
}

impl ServerVault {
    fn new(vault: RemoteVault, access: VaultAccess) -> Self {
        let role = match vault.role {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Editor => "editor",
            Role::Viewer => "viewer",
            Role::Guest => "guest",
            Role::Unknown => "unknown",
        };
        Self {
            id: vault.id.as_str().to_owned(),
            name: vault.name,
            role: role.to_owned(),
            protection: vault.encryption_mode.into(),
            access,
            team_id: vault.team_id.map(|team| team.as_str().to_owned()),
            member_count: vault.member_count,
            note_count: vault
                .summary
                .map(|summary| u32::try_from(summary.note_count).unwrap_or(u32::MAX)),
        }
    }
}

/// What someone can do in a vault that they are invited to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum InviteRole {
    Admin,
    Editor,
    Viewer,
    Guest,
}

impl From<InviteRole> for Role {
    fn from(role: InviteRole) -> Self {
        match role {
            InviteRole::Admin => Self::Admin,
            InviteRole::Editor => Self::Editor,
            InviteRole::Viewer => Self::Viewer,
            InviteRole::Guest => Self::Guest,
        }
    }
}

/// What the account can do with the content of a vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VaultAccess {
    Open,
    /// The key of the account is not on this phone.
    Locked,
    /// Another member has to share the key first.
    Waiting,
    /// No member can open the content any more.
    Lost,
}

/// One server and the account that is signed in there. The app keeps one for each address, because
/// each renews its session alone.
#[derive(uniffi::Object)]
pub struct Server {
    client: Client,
    sign_in: Mutex<Option<BrowserSignIn>>,
}

#[uniffi::export]
impl Server {
    /// `device_name` is how the person finds this phone among their devices, and `system` is `ios` or
    /// `android`.
    #[uniffi::constructor]
    pub fn new(
        address: &str,
        device_name: String,
        system: String,
        keychain: Arc<dyn PhoneKeychain>,
    ) -> Result<Self, CoreError> {
        let transport = Arc::new(HttpTransport::new(USER_AGENT));
        Self::over(address, device_name, system, keychain, transport)
    }

    /// The address as it is stored and shown.
    pub fn address(&self) -> String {
        self.client.server().to_string()
    }

    /// Asks whether a server that this app can use answers there.
    pub fn check(&self) -> Result<(), CoreError> {
        self.capabilities().map(drop)
    }

    pub fn account(&self) -> Result<Option<Account>, CoreError> {
        Ok(self.client.account()?.map(Account::from))
    }

    /// The email of the account that someone removed this phone from, until the next sign-in.
    pub fn removed_from(&self) -> Result<Option<String>, CoreError> {
        Ok(self.client.removed_from()?)
    }

    /// The page to open in the browser of the system. It belongs to this sign-in, so it goes into no
    /// log. A sign-in from before ends.
    pub fn begin_sign_in(&self, registers: bool) -> Result<String, CoreError> {
        let page = match registers || self.capabilities()?.is_unclaimed {
            true => BrowserPage::Register,
            false => BrowserPage::SignIn,
        };
        let sign_in = self.client.sign_in_by_link(page)?;
        let page = sign_in.page().to_owned();
        *self.waiting() = Some(sign_in);
        Ok(page)
    }

    /// Takes the link that the page came back with. Any website can open such a link, so one that does
    /// not belong to this sign-in is an error and the sign-in goes on.
    pub fn finish_sign_in(&self, link: &str) -> Result<Account, CoreError> {
        let expired = || CoreError::from(Error::SignInExpired);
        let link = Url::parse(link).map_err(|_| expired())?;
        let field = |name: &str| {
            let mut fields = link.query_pairs();
            let field = fields.find(|(key, _)| key == name);
            field.map(|(_, value)| value.into_owned())
        };
        let (state, code) = field("state").zip(field("code")).ok_or_else(expired)?;
        let mut waiting = self.waiting();
        let sign_in = waiting.take_if(|sign_in| sign_in.take_link(&state, &code));
        drop(waiting);
        let sign_in = sign_in.ok_or_else(expired)?;
        let account = sign_in.wait(&AtomicBool::new(false))?;
        account.map(Account::from).ok_or_else(expired)
    }

    /// Ends the session on this phone even when the server cannot be told, which is then the error.
    pub fn sign_out(&self, everywhere: bool) -> Result<(), CoreError> {
        Ok(self.client.sign_out(everywhere)?)
    }

    /// Where the person changes the account. The address opens the account, once, for a minute, so it
    /// goes into no log.
    pub fn account_page(&self) -> Result<String, CoreError> {
        Ok(self.client.account_page()?)
    }

    /// Opens the keys with the password or the recovery key. Returns a new recovery key when the
    /// account got its keys just now. Nobody can show it again.
    pub fn unlock_keys(&self, typed: String) -> Result<Option<String>, CoreError> {
        let recovery = self.client.unlock_keys_with(&Secret::new(typed))?;
        Ok(recovery.map(|key| key.to_printable().to_string()))
    }

    pub fn vaults(&self) -> Result<Vec<ServerVault>, CoreError> {
        let has_keys = self.signed_in()?.has_keys();
        let vaults = self.client.vaults_with_summary()?.into_iter();
        vaults
            .map(|vault| {
                let access = self.listed_access(&vault, has_keys)?;
                Ok(ServerVault::new(vault, access))
            })
            .collect()
    }

    /// The app chooses the `id`, a UUID, and uses it again after a lost answer, so that no second
    /// vault appears.
    pub fn create_vault(
        &self,
        id: String,
        name: &str,
        protection: Protection,
    ) -> Result<ServerVault, CoreError> {
        let is_private = protection == Protection::Private;
        if is_private && !self.signed_in()?.has_keys() {
            return Err(Error::KeysLocked.into());
        }
        let id = VaultId::new(id);
        let vault = self.client.create_vault(&NewVault {
            id: &id,
            name,
            encryption_mode: protection.into(),
            team: None,
        })?;
        if is_private && matches!(self.client.vault_key_of(&vault)?, VaultKeyAccess::Unset) {
            self.client.create_vault_key(&id)?;
        }
        Ok(ServerVault::new(vault, VaultAccess::Open))
    }

    /// Deletes a vault with its files and their history, for every member.
    pub fn delete_vault(&self, id: String) -> Result<(), CoreError> {
        Ok(self.client.delete_vault(&VaultId::new(id))?)
    }

    /// A vault without a key gets one here when the account owns it and it has no content.
    pub fn vault_access(&self, id: String) -> Result<VaultAccess, CoreError> {
        let vault = self.client.vault(&VaultId::new(id))?;
        match self.client.vault_key_of(&vault) {
            Ok(VaultKeyAccess::Unset) => {
                self.client.create_vault_key(&vault.id)?;
                Ok(VaultAccess::Open)
            }
            access => Ok(describe(access)?),
        }
    }

    /// The app chooses the `id`, a UUID, and uses it again after a lost answer, so that nobody is
    /// invited twice. `note` is the one that a guest may edit. Returns the link to send, which opens
    /// the vault, so it goes into no log. A server that sends the invitation itself may give none.
    pub fn invite(
        &self,
        vault: String,
        id: String,
        email: String,
        role: InviteRole,
        note: Option<String>,
    ) -> Result<Option<String>, CoreError> {
        let vault = VaultId::new(vault);
        let VaultKeyAccess::Open(key) = self.client.vault_key(&vault)? else {
            return Err(Error::KeysLocked.into());
        };
        let grants = note.map(|path| Grant {
            path,
            can_write: true,
        });
        let invite = NewInvite {
            id,
            email,
            role: role.into(),
            grants: grants.into_iter().collect(),
        };
        let link = self.client.invite(&vault, &key, &invite)?.link;
        Ok(link.map(|link| link.expose().to_owned()))
    }

    /// Joins the vault of an invitation link. `key` is what the link has after `k=`. Without it a
    /// member has to share the key of a private vault first.
    pub fn accept_invite(
        &self,
        token: &str,
        key: Option<String>,
    ) -> Result<ServerVault, CoreError> {
        let has_keys = self.signed_in()?.has_keys();
        let fragment = key.map(|key| format!("k={key}"));
        let joined = self
            .client
            .accept_invite_link(&InviteSecrets::parse(token, fragment.as_deref())?)?;
        let access = match joined.key {
            Some(Ok(())) => VaultAccess::Open,
            _ => self.listed_access(&joined.vault, has_keys)?,
        };
        Ok(ServerVault::new(joined.vault, access))
    }

    /// Which device the server sees, for the requests that TypeScript still makes.
    pub fn device_id(&self) -> Result<String, CoreError> {
        Ok(self.client.device_id()?.as_str().to_owned())
    }

    /// The token for the requests that TypeScript still makes. It gives back the one that the server
    /// `refused`, so that only this side renews the session.
    pub fn access_token(&self, refused: Option<String>) -> Result<String, CoreError> {
        let token = match refused {
            Some(refused) => self.client.renew(&Secret::new(refused))?,
            None => self.client.access_token()?,
        };
        Ok(token.expose().to_owned())
    }

    /// The key of a vault in base64, for the sync that is still in TypeScript. Nothing when this phone
    /// cannot open the vault.
    pub fn vault_key(&self, id: String) -> Result<Option<String>, CoreError> {
        match self.client.vault_key(&VaultId::new(id)) {
            Ok(VaultKeyAccess::Open(key)) => Ok(Some(key.to_base64().to_string())),
            Ok(_) | Err(Error::KeysLocked) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

impl Server {
    fn over(
        address: &str,
        device_name: String,
        system: String,
        keychain: Arc<dyn PhoneKeychain>,
        transport: Arc<dyn Transport>,
    ) -> Result<Self, CoreError> {
        Ok(Self {
            client: Client::new(ClientOptions {
                server: address.parse()?,
                device: DeviceInfo {
                    name: device_name,
                    kind: system,
                },
                transport,
                secrets: Arc::new(PhoneSecrets(keychain)),
                clock: Arc::new(SystemClock),
            }),
            sign_in: Mutex::new(None),
        })
    }

    fn capabilities(&self) -> Result<Capabilities, CoreError> {
        let capabilities = self.client.capabilities()?;
        match capabilities.browser_sign_in {
            true => Ok(capabilities),
            false => Err(Error::ServerTooOld.into()),
        }
    }

    fn signed_in(&self) -> Result<sync_client::Account, Error> {
        self.client.account()?.ok_or(Error::SignedOut)
    }

    /// Asks the server only about the vaults for which the list does not say enough.
    fn listed_access(&self, vault: &RemoteVault, has_keys: bool) -> Result<VaultAccess, Error> {
        if vault.encryption_mode == EncryptionMode::Managed {
            return Ok(VaultAccess::Open);
        }
        if !has_keys {
            return Ok(VaultAccess::Locked);
        }
        match (vault.has_key, vault.role) {
            (true, _) => Ok(VaultAccess::Open),
            (false, Role::Owner) => describe(self.client.vault_key_of(vault)),
            (false, _) => Ok(VaultAccess::Waiting),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Option<BrowserSignIn>> {
        self.sign_in.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A vault without a key counts as open, because its owner gets the key when it is first used.
fn describe(access: Result<VaultKeyAccess, Error>) -> Result<VaultAccess, Error> {
    match access {
        Ok(VaultKeyAccess::Open(_) | VaultKeyAccess::Unset) => Ok(VaultAccess::Open),
        Ok(VaultKeyAccess::Waiting) => Ok(VaultAccess::Waiting),
        Ok(VaultKeyAccess::Lost) => Ok(VaultAccess::Lost),
        Err(Error::KeysLocked) => Ok(VaultAccess::Locked),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pretty_assertions::assert_eq;
    use sync_test_server::{Rules, TestServer};

    use super::*;
    use crate::{KeychainFailure, Problem};

    const EMAIL: &str = "ada@example.org";
    const PASSWORD: &str = "a long password";
    const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";

    #[derive(Default)]
    struct Keychain(Mutex<HashMap<String, Vec<u8>>>);

    impl PhoneKeychain for Keychain {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, KeychainFailure> {
            Ok(self.0.lock().unwrap().get(&name).cloned())
        }

        fn write(&self, name: String, value: Vec<u8>) -> Result<(), KeychainFailure> {
            self.0.lock().unwrap().insert(name, value);
            Ok(())
        }

        fn remove(&self, name: String) -> Result<(), KeychainFailure> {
            self.0.lock().unwrap().remove(&name);
            Ok(())
        }
    }

    fn connect(server: &TestServer, keychain: &Arc<Keychain>) -> Server {
        let transport = Arc::new(server.clone());
        let (name, system) = ("Phone".to_owned(), "ios".to_owned());
        Server::over(
            "https://sync.invalid",
            name,
            system,
            keychain.clone(),
            transport,
        )
        .unwrap()
    }

    fn problem<T: std::fmt::Debug>(answer: Result<T, CoreError>) -> Problem {
        let CoreError::Failed { problem, .. } = answer.unwrap_err();
        problem
    }

    #[test]
    fn a_phone_signs_in_and_makes_a_private_vault() {
        let server = TestServer::new(Arc::new(SystemClock));
        server.set_rules(Rules {
            leads_in: true,
            ..Rules::default()
        });
        let keychain = Arc::new(Keychain::default());
        let phone = connect(&server, &keychain);
        let page = phone.begin_sign_in(false).unwrap();
        assert!(page.contains("mode=register"));
        let link = server.browse(&page, EMAIL, PASSWORD).unwrap();
        let foreign = link.replace("state=", "state=x");
        let refused = phone.finish_sign_in(&foreign);
        assert_eq!(problem(refused), Problem::SignInExpired);
        let account = phone.finish_sign_in(&link).unwrap();
        assert_eq!((account.email.as_str(), account.has_keys), (EMAIL, false));
        let again = phone.finish_sign_in(&link);
        assert_eq!(problem(again), Problem::SignInExpired);

        let create = || phone.create_vault(VAULT.to_owned(), "Diary", Protection::Private);
        assert_eq!(problem(create()), Problem::KeysLocked);
        assert_eq!(phone.vaults().unwrap(), []);
        assert!(phone.unlock_keys(PASSWORD.to_owned()).unwrap().is_some());
        let vault = create().unwrap();
        assert_eq!(create().unwrap().id, vault.id);
        let access = |phone: &Server| phone.vaults().unwrap()[0].access;
        assert_eq!(access(&phone), VaultAccess::Open);
        let second = connect(&server, &Arc::default());
        let page = second.begin_sign_in(false).unwrap();
        let link = server.browse(&page, EMAIL, PASSWORD).unwrap();
        second.finish_sign_in(&link).unwrap();
        assert_eq!(access(&second), VaultAccess::Locked);
        assert_eq!(second.vault_key(VAULT.to_owned()).unwrap(), None);
        assert!(second.unlock_keys(PASSWORD.to_owned()).unwrap().is_none());
        assert_eq!(access(&second), VaultAccess::Open);
        let key = phone.vault_key(VAULT.to_owned()).unwrap();
        assert!(key.is_some());

        let guest = "bob@example.org".to_owned();
        let invite =
            |role| phone.invite(VAULT.to_owned(), "i".to_owned(), guest.clone(), role, None);
        let link = invite(InviteRole::Editor).unwrap().unwrap();
        let (address, link_key) = link.split_once("#k=").unwrap();
        let token = address.rsplit('/').next().unwrap();
        let friend = connect(&server, &Arc::default());
        let page = friend.begin_sign_in(true).unwrap();
        let link = server.browse(&page, &guest, PASSWORD).unwrap();
        friend.finish_sign_in(&link).unwrap();
        let join = || friend.accept_invite(token, Some(link_key.to_owned()));
        assert_eq!(problem(join()), Problem::KeysLocked);
        friend.unlock_keys(PASSWORD.to_owned()).unwrap();
        assert_eq!(join().unwrap().access, VaultAccess::Open);
        assert_eq!(friend.vault_key(VAULT.to_owned()).unwrap(), key);

        let restarted = connect(&server, &keychain);
        assert!(restarted.account().unwrap().unwrap().has_keys);
        assert_eq!(restarted.vault_key(VAULT.to_owned()).unwrap(), key);
        let token = restarted.access_token(None).unwrap();
        assert_ne!(restarted.access_token(Some(token.clone())).unwrap(), token);

        restarted.sign_out(false).unwrap();
        assert_eq!(restarted.account().unwrap(), None);
        assert_eq!(problem(restarted.vaults()), Problem::SignedOut);
        assert!(!server.has_seen(PASSWORD));
    }
}
