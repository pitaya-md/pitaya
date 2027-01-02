use serde::{Deserialize, Serialize};
use sync::{
    AccountKeys, CryptoError, DeviceId, Fingerprint, IdentityKey, KdfSalt, PublicKey, RecoveryKey,
    RecoveryWrappedIdentityKey, UserId, WrappedIdentityKey, is_password_long_enough,
    wire::{AccountKeyRecord, Device, Prelogin, RecoveryRecord, WireError, parse_devices},
};

use crate::{
    Client, Error, Method, Result,
    client::{Call, Tokens, parse_json, segment},
    session::{DeletedAccount, Session, Stored, new_device_id},
    slot::AccountSlot,
};
use secrets::{Password, Secret};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub user_id: UserId,
    pub email: String,
    pub display_name: Option<String>,
    /// The key that opens the vaults of the account, as this device holds it. Without it the person
    /// has to enter the password again.
    pub key: Option<Fingerprint>,
}

impl Account {
    pub fn has_keys(&self) -> bool {
        self.key.is_some()
    }
}

#[derive(Debug)]
pub struct SignedIn {
    pub account: Account,
    /// Set when the account got its keys just now. The person has to write it down, because
    /// nobody can show it again.
    pub recovery_key: Option<RecoveryKey>,
}

#[derive(Serialize)]
struct NewKeys {
    kdf_salt: KdfSalt,
    public_key: PublicKey,
    encrypted_private_key: WrappedIdentityKey,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_wrapped_private_key: Option<RecoveryWrappedIdentityKey>,
}

struct NewAccountKeys {
    auth: Secret,
    identity: IdentityKey,
    record: NewKeys,
}

impl NewAccountKeys {
    fn create(
        password: &Password,
        identity: IdentityKey,
        recovery: Option<&RecoveryKey>,
    ) -> Result<Self> {
        let salt = KdfSalt::generate()?;
        let keys = AccountKeys::derive(password.expose(), &salt)?;
        let record = NewKeys {
            kdf_salt: salt,
            public_key: *identity.public_key(),
            encrypted_private_key: keys.wrap.wrap(&identity)?,
            recovery_wrapped_private_key: recovery
                .map(|recovery| recovery.wrap(&identity))
                .transpose()?,
        };
        Ok(Self {
            auth: Secret::new(keys.auth.to_base64url()),
            identity,
            record,
        })
    }
}

impl Client {
    /// The account that is signed in on this device.
    pub fn account(&self) -> Result<Option<Account>> {
        self.with_stored(|stored| {
            let session = stored.session.as_ref();
            session
                .filter(|session| self.is_for(session))
                .map(Session::account)
        })
    }

    /// Signs in. An account from before end-to-end encryption gets its keys on the way.
    pub fn sign_in(&self, email: &str, password: &Password) -> Result<SignedIn> {
        let email = email.trim();
        match self.prelogin(email)? {
            Prelogin::Derived { salt } => {
                let keys = AccountKeys::derive(password.expose(), &salt)?;
                let answer = self.log_in(email, &Secret::new(keys.auth.to_base64url()))?;
                let wrapped = match answer.wrapped_identity {
                    Some(wrapped) => Some(wrapped),
                    None => self.key_record_with(&answer.session)?.encrypted_private_key,
                };
                let mut session = answer.session;
                if let Some(wrapped) = wrapped {
                    let identity = keys.wrap.unwrap(&wrapped)?;
                    session.identity_key = Some(Secret::new(identity.to_base64()));
                }
                let signed_in = self.start(session, None)?;
                match signed_in.account.has_keys() {
                    true => Ok(signed_in),
                    false => self.with_keys(signed_in, self.unlock_keys(password)),
                }
            }
            Prelogin::PlainPassword => {
                let answer = self.log_in(email, password)?;
                let signed_in = self.start(answer.session, None)?;
                self.with_keys(signed_in, self.create_keys(password, None).map(Some))
            }
        }
    }

    /// A new session of an account that had no keys. Without them it still counts.
    fn with_keys(
        &self,
        signed_in: SignedIn,
        keys: Result<Option<RecoveryKey>>,
    ) -> Result<SignedIn> {
        match keys {
            Ok(recovery_key) => Ok(SignedIn {
                account: self.signed_in_account()?,
                recovery_key,
            }),
            Err(error) => {
                log::warn!("the account did not get its encryption keys: {error}");
                Ok(signed_in)
            }
        }
    }

    /// The email of the account that someone removed this device from. The next sign-in forgets it.
    pub fn removed_from(&self) -> Result<Option<String>> {
        self.with_stored(|stored| stored.removed_from.clone())
    }

    /// The account that was deleted while this device was signed in to it. The next sign-in forgets it.
    pub fn deleted_account(&self) -> Result<Option<DeletedAccount>> {
        self.with_stored(|stored| stored.deleted_account.clone())
    }

    pub fn register(
        &self,
        email: &str,
        password: &Password,
        display_name: &str,
    ) -> Result<SignedIn> {
        #[derive(Serialize)]
        struct Body<'a> {
            email: &'a str,
            password: &'a Secret,
            display_name: &'a str,
            #[serde(flatten)]
            keys: &'a NewKeys,
        }
        check_strength(password)?;
        let email = email.trim();
        self.prelogin(email)?;
        let recovery = RecoveryKey::generate()?;
        let created = NewAccountKeys::create(password, IdentityKey::generate()?, Some(&recovery))?;
        self.run(
            Call::new(Method::Post, "/auth/v1/register")
                .without_session()
                .json(&Body {
                    email,
                    password: &created.auth,
                    display_name,
                    keys: &created.record,
                }),
        )?;
        let mut session = self.log_in(email, &created.auth)?.session;
        session.identity_key = Some(Secret::new(created.identity.to_base64()));
        if session.display_name.is_none() {
            session.display_name = Some(display_name.to_owned());
        }
        self.start(session, Some(recovery))
    }

    /// Ends the session on this device even when the server cannot be told. The error then says
    /// that the server still accepts the old tokens until they expire.
    pub fn sign_out(&self, everywhere: bool) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            all_devices: bool,
        }
        if self.account()?.is_none() {
            return self.unlist_account();
        }
        let told = self.run(Call::new(Method::Post, "/auth/v1/logout").json(&Body {
            all_devices: everywhere,
        }));
        self.exclusively(|| self.update_stored(|stored| stored.session = None))?;
        self.unlist_account()?;
        match told {
            Err(Error::SignedOut) => Ok(()),
            told => told,
        }
    }

    /// Opens the keys of the account on this device, or creates them for an account that has none.
    /// Returns the recovery key of new keys.
    pub fn unlock_keys(&self, password: &Password) -> Result<Option<RecoveryKey>> {
        self.open_or_create_keys(password, true)
    }

    /// An account without a salt proves its password by sending it, unless `can_be_sent` is false.
    fn open_or_create_keys(
        &self,
        password: &Password,
        can_be_sent: bool,
    ) -> Result<Option<RecoveryKey>> {
        let mut record = self.key_record()?;
        if record.encrypted_private_key.is_none() {
            let salt = record.kdf_salt.filter(|_| record.kdf_version > 0);
            if salt.is_none() && !can_be_sent {
                return Err(Error::WrongPassword);
            }
            let refused = match self.create_keys(password, salt.as_ref()) {
                Ok(recovery_key) => return Ok(Some(recovery_key)),
                Err(refused) => refused,
            };
            // Another device was faster. Its keys came with another salt, so the server can also say
            // that the password is wrong.
            let can_be_late =
                matches!(refused, Error::WrongPassword) || refused.code() == Some("keys_exist");
            if !can_be_late {
                return Err(refused);
            }
            record = self.key_record()?;
            if record.encrypted_private_key.is_none() {
                return Err(refused);
            }
        }
        let (_, identity) = open_keys(password, &record)?;
        self.keep_identity(&identity)?;
        Ok(None)
    }

    /// Opens the keys with what the person typed, which can also be the recovery key. A long password
    /// can look like one. Whatever the server answers, such a text never goes to it.
    pub fn unlock_keys_with(&self, typed: &Secret) -> Result<Option<RecoveryKey>> {
        if let Ok(recovery) = RecoveryKey::parse(typed.expose()) {
            return match self.recover_keys(&recovery) {
                Ok(()) => Ok(None),
                Err(Error::NotFound | Error::WrongRecoveryKey) => {
                    self.open_or_create_keys(typed, false)
                }
                Err(error) => Err(error),
            };
        }
        self.unlock_keys(typed)
    }

    fn recover_keys(&self, recovery: &RecoveryKey) -> Result<()> {
        let record = self.read(Call::new(Method::Get, "/account/v1/me/recovery"))?;
        let identity = open_with_recovery_key(recovery, &RecoveryRecord::parse(&record)?)?;
        self.keep_identity(&identity)
    }

    /// Returns a recovery key when the account got its keys on the way.
    pub fn change_password(
        &self,
        current: &Password,
        new: &Password,
    ) -> Result<Option<RecoveryKey>> {
        #[derive(Serialize)]
        struct Body<'a> {
            current_password: &'a Secret,
            new_password: &'a Secret,
            kdf_salt: KdfSalt,
            encrypted_private_key: WrappedIdentityKey,
        }
        check_strength(new)?;
        let mut record = self.key_record()?;
        let mut recovery_key = None;
        if record.encrypted_private_key.is_none() {
            recovery_key = self.unlock_keys(current)?;
            record = self.key_record()?;
        }
        let (keys, identity) = open_keys(current, &record)?;
        let created = NewAccountKeys::create(new, identity, None)?;
        let call = Call::new(Method::Put, "/account/v1/me/password").json(&Body {
            current_password: &Secret::new(keys.auth.to_base64url()),
            new_password: &created.auth,
            kdf_salt: created.record.kdf_salt,
            encrypted_private_key: created.record.encrypted_private_key,
        });
        self.run(call).map_err(wrong_password)?;
        self.keep_identity(&created.identity)?;
        Ok(recovery_key)
    }

    /// Sets a new password with the token from the email. Without the recovery key the account gets
    /// a new identity, and other members have to share their vaults with it again. Vaults that
    /// nobody else can open are lost.
    pub fn reset_password(
        &self,
        token: &Secret,
        new: &Password,
        recovery: Option<&RecoveryKey>,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Prepare<'a> {
            token: &'a Secret,
        }
        #[derive(Serialize)]
        struct Body<'a> {
            token: &'a Secret,
            password: &'a Secret,
            #[serde(flatten)]
            keys: &'a NewKeys,
        }
        check_strength(new)?;
        let prepared = self.read(
            Call::new(Method::Post, "/account/v1/password/reset/prepare")
                .without_session()
                .repeatable()
                .json(&Prepare { token }),
        )?;
        let prepared = RecoveryRecord::parse(&prepared)?;
        let identity = match recovery {
            Some(recovery) => open_with_recovery_key(recovery, &prepared)?,
            None => IdentityKey::generate()?,
        };
        let created = NewAccountKeys::create(new, identity, recovery)?;
        self.run(
            Call::new(Method::Post, "/account/v1/password/reset")
                .without_session()
                .json(&Body {
                    token,
                    password: &created.auth,
                    keys: &created.record,
                }),
        )
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(parse_devices(
            &self.read(Call::new(Method::Get, "/devices/v1/"))?,
        )?)
    }

    /// Signs a device out. Nothing happens to the files on it.
    pub fn revoke_device(&self, device: &DeviceId) -> Result<()> {
        self.run(Call::new(Method::Delete, device_path(device)).repeatable())
    }

    /// The private key of the account.
    pub(crate) fn identity(&self) -> Result<IdentityKey> {
        self.session()?.identity()
    }

    fn prelogin(&self, email: &str) -> Result<Prelogin> {
        #[derive(Serialize)]
        struct Body<'a> {
            email: &'a str,
        }
        let call = Call::new(Method::Post, "/auth/v1/prelogin")
            .without_session()
            .repeatable()
            .json(&Body { email });
        match self.read(call) {
            Ok(json) => Ok(Prelogin::parse(&json)?),
            Err(error) if error.is_unknown_request() => Err(Error::ServerTooOld),
            Err(error) => Err(error),
        }
    }

    fn log_in(&self, email: &str, password: &Secret) -> Result<LoginAnswer> {
        #[derive(Serialize)]
        struct Body<'a> {
            email: &'a str,
            password: &'a Secret,
            device_id: DeviceId,
            device_name: &'a str,
            device_type: &'a str,
        }
        self.as_device(|device_id| {
            let device = self.device();
            let call = Call::new(Method::Post, "/auth/v1/login")
                .without_session()
                .json(&Body {
                    email,
                    password,
                    device_id,
                    device_name: &device.name,
                    device_type: &device.kind,
                });
            let answer = self.read(call).map_err(wrong_password);
            let answer = answer.map_err(|error| error.at_limit(Error::TooManyDevices))?;
            LoginAnswer::parse(&answer, email)
        })
    }

    /// Trades the code that the browser brought for a session, without the keys of the account.
    pub(crate) fn redeem(
        &self,
        code: &Secret,
        verifier: &Secret,
        redirect: &str,
    ) -> Result<Account> {
        #[derive(Serialize)]
        struct Body<'a> {
            code: &'a Secret,
            code_verifier: &'a Secret,
            redirect_uri: &'a str,
            device_id: DeviceId,
            device_name: &'a str,
            device_type: &'a str,
        }
        let answer = self.as_device(|device_id| {
            let device = self.device();
            let call = Call::new(Method::Post, "/auth/v1/token")
                .without_session()
                .json(&Body {
                    code,
                    code_verifier: verifier,
                    redirect_uri: redirect,
                    device_id,
                    device_name: &device.name,
                    device_type: &device.kind,
                });
            let answer = self.read(call);
            let answer = answer.map_err(|error| error.at_limit(Error::TooManyDevices))?;
            LoginAnswer::parse(&answer, "")
        })?;
        Ok(self.start(answer.session, None)?.account)
    }

    /// Signs in as this device, or as a new one when another account has this one.
    fn as_device<T>(&self, sign_in: impl Fn(DeviceId) -> Result<T>) -> Result<T> {
        match sign_in(self.device_id()?) {
            Err(Error::Rejected(error)) if error.code.as_deref() == Some("device_conflict") => {
                self.update_stored(|stored| stored.device_id = new_device_id())?;
                sign_in(self.device_id()?)
            }
            answer => answer,
        }
    }

    fn start(&self, session: Session, recovery_key: Option<RecoveryKey>) -> Result<SignedIn> {
        let account = session.account();
        let expected = match self.slot() {
            AccountSlot::First => None,
            AccountSlot::Of(user) => Some(user),
            AccountSlot::New => {
                let account = self.keep_apart(self.apart(session)?)?;
                return Ok(SignedIn {
                    account,
                    recovery_key,
                });
            }
        };
        if expected.is_some_and(|expected| *expected != account.user_id) {
            self.end(self.apart(session)?);
            return Err(Error::OtherAccount);
        }
        self.exclusively(|| {
            self.update_stored(|stored| {
                stored.session = Some(session);
                stored.removed_from = None;
                stored.deleted_account = None;
            })
        })?;
        self.list_account()?;
        Ok(SignedIn {
            account,
            recovery_key,
        })
    }

    /// A session that does not go into the slot of this client.
    fn apart(&self, session: Session) -> Result<Stored> {
        Ok(Stored {
            device_id: self.device_id()?,
            session: Some(session),
            removed_from: None,
            deleted_account: None,
        })
    }

    fn signed_in_account(&self) -> Result<Account> {
        self.account()?.ok_or(Error::SignedOut)
    }

    /// Gives an account its first keys: one from before end-to-end encryption, or one that was made
    /// in the browser, which has a `salt` already.
    fn create_keys(&self, password: &Password, salt: Option<&KdfSalt>) -> Result<RecoveryKey> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            only_if_missing: Option<bool>,
            current_password: &'a Secret,
            password: &'a Secret,
            #[serde(flatten)]
            keys: &'a NewKeys,
        }
        let derived = salt
            .map(|salt| AccountKeys::derive(password.expose(), salt))
            .transpose()?
            .map(|keys| Secret::new(keys.auth.to_base64url()));
        let recovery = RecoveryKey::generate()?;
        let created = NewAccountKeys::create(password, IdentityKey::generate()?, Some(&recovery))?;
        let call = Call::new(Method::Put, "/account/v1/me/keys").json(&Body {
            only_if_missing: salt.map(|_| true),
            current_password: derived.as_ref().unwrap_or(password),
            password: &created.auth,
            keys: &created.record,
        });
        self.run(call).map_err(wrong_password)?;
        self.keep_identity(&created.identity)?;
        Ok(recovery)
    }

    fn keep_identity(&self, identity: &IdentityKey) -> Result<()> {
        let key = Secret::new(identity.to_base64());
        self.exclusively(|| {
            self.update_stored(|stored| {
                if let Some(session) = &mut stored.session {
                    session.identity_key = Some(key);
                }
            })
        })
    }

    pub(crate) fn key_record(&self) -> Result<AccountKeyRecord> {
        let json = self.read(Call::new(Method::Get, "/account/v1/me/keys"))?;
        Ok(AccountKeyRecord::parse(&json)?)
    }

    /// Asks for the keys of a session that is not kept yet.
    fn key_record_with(&self, session: &Session) -> Result<AccountKeyRecord> {
        let bearer = ["Bearer ", session.access_token.expose()].concat();
        let call = Call::new(Method::Get, "/account/v1/me/keys")
            .without_session()
            .header("Authorization", bearer);
        Ok(AccountKeyRecord::parse(&self.read(call)?)?)
    }
}

impl Session {
    pub(crate) fn account(&self) -> Account {
        Account {
            user_id: self.user_id.clone(),
            email: self.email.clone(),
            display_name: self.display_name.clone(),
            key: self
                .identity()
                .ok()
                .map(|identity| identity.public_key().fingerprint()),
        }
    }

    fn identity(&self) -> Result<IdentityKey> {
        let key = self.identity_key.as_ref().ok_or(Error::KeysLocked)?;
        IdentityKey::from_base64(key.expose()).map_err(|_| Error::KeysLocked)
    }
}

struct LoginAnswer {
    session: Session,
    wrapped_identity: Option<WrappedIdentityKey>,
}

/// The server sends these next to the tokens or inside of `user`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Profile {
    user_id: Option<UserId>,
    email: Option<String>,
    display_name: Option<String>,
    encrypted_private_key: Option<String>,
}

impl LoginAnswer {
    fn parse(json: &[u8], email: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Raw {
            user_id: Option<UserId>,
            email: Option<String>,
            display_name: Option<String>,
            encrypted_private_key: Option<String>,
            user: Option<Profile>,
        }
        let tokens = Tokens::parse(json)?;
        let raw: Raw = parse_json(json)?;
        let nested = raw.user.unwrap_or_default();
        let given = |text: &String| !text.is_empty();
        let user_id = raw
            .user_id
            .or(nested.user_id)
            .ok_or_else(|| missing("user_id"))?;
        let wrapped_identity = raw
            .encrypted_private_key
            .or(nested.encrypted_private_key)
            .filter(given)
            .map(|key| key.parse())
            .transpose()
            .map_err(WireError::from)?;
        Ok(Self {
            session: Session {
                access_token: tokens.access_token,
                refresh_token: tokens
                    .refresh_token
                    .ok_or_else(|| missing("refresh_token"))?,
                user_id,
                email: raw
                    .email
                    .or(nested.email)
                    .filter(given)
                    .unwrap_or_else(|| email.to_owned()),
                display_name: raw.display_name.or(nested.display_name).filter(given),
                identity_key: None,
            },
            wrapped_identity,
        })
    }
}

fn missing(field: &'static str) -> Error {
    Error::Unexpected(WireError::Json(serde::de::Error::missing_field(field)))
}

pub(crate) fn open_with_recovery_key(
    recovery: &RecoveryKey,
    record: &RecoveryRecord,
) -> Result<IdentityKey> {
    let wrapped = record.recovery_wrapped_private_key.as_ref();
    let identity = wrapped.and_then(|wrapped| recovery.unwrap(wrapped).ok());
    let is_known = |identity: &IdentityKey| {
        let known = record.public_key.as_ref();
        known.is_none_or(|known| known == identity.public_key())
    };
    identity.filter(is_known).ok_or(Error::WrongRecoveryKey)
}

fn open_keys(password: &Password, record: &AccountKeyRecord) -> Result<(AccountKeys, IdentityKey)> {
    let salt = record.kdf_salt.ok_or(CryptoError::InvalidSalt)?;
    let wrapped = record
        .encrypted_private_key
        .ok_or(CryptoError::UnsupportedFormat)?;
    let keys = AccountKeys::derive(password.expose(), &salt)?;
    let identity = keys
        .wrap
        .unwrap(&wrapped)
        .map_err(|_| Error::WrongPassword)?;
    Ok((keys, identity))
}

fn check_strength(password: &Password) -> Result<()> {
    if is_password_long_enough(password.expose()) {
        Ok(())
    } else {
        Err(Error::PasswordTooShort)
    }
}

pub(crate) fn wrong_password(error: Error) -> Error {
    match error {
        Error::SignedOut => Error::WrongPassword,
        error => error,
    }
}

fn device_path(device: &DeviceId) -> String {
    format!("/devices/v1/{}", segment(device.as_str()))
}
