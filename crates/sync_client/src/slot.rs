//! The accounts of one server on this computer. The first keeps the entry of the keychain that has
//! only the address of the server. Every other one has an entry with the id of its person, and one
//! more entry lists these, because a keychain cannot be asked for its names.

use language::tr;
use parking_lot::Mutex;
use secrets::{SecretError, SecretStore};
use serde::{Deserialize, Serialize};
use sync::UserId;

use crate::{Account, Client, Error, Result, ServerUrl, client::ClientOptions, session::Stored};

/// Which account of a server a [`Client`] acts for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountSlot {
    /// Whoever is signed in there. Another person can take it after the one before signed out.
    First,
    /// This person and nobody else.
    Of(UserId),
    /// Nobody yet. A sign-in puts the account into its own slot, not into this client.
    New,
}

/// An account next to the first one, also after its session ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownAccount {
    pub user_id: UserId,
    pub email: String,
}

static LISTS: Mutex<()> = Mutex::new(());

impl AccountSlot {
    pub(crate) fn entry(&self, server: &ServerUrl) -> Option<String> {
        match self {
            Self::First => Some(server.as_str().to_owned()),
            Self::Of(user) => Some(format!("{server} account {user}")),
            Self::New => None,
        }
    }
}

fn list_entry(server: &ServerUrl) -> String {
    format!("{server} accounts")
}

fn read_list(options: &ClientOptions) -> Result<Vec<KnownAccount>> {
    let Some(bytes) = options.secrets.get(&list_entry(&options.server))? else {
        return Ok(Vec::new());
    };
    serde_json::from_slice(&bytes).map_err(|_| {
        SecretError(tr!("the list of accounts is not one that this version can read").into()).into()
    })
}

fn change_list(options: &ClientOptions, change: impl FnOnce(&mut Vec<KnownAccount>)) -> Result<()> {
    let _turn = LISTS.lock();
    let before = read_list(options)?;
    let mut list = before.clone();
    change(&mut list);
    if list == before {
        return Ok(());
    }
    let bytes = serde_json::to_vec(&list).map_err(|error| SecretError(error.to_string()))?;
    Ok(options.secrets.set(&list_entry(&options.server), &bytes)?)
}

fn is_signed_in(secrets: &dyn SecretStore, entry: Option<String>, user: &UserId) -> Result<bool> {
    let Some(entry) = entry else {
        return Ok(false);
    };
    let session = Stored::load(secrets, &entry)?.session;
    Ok(session.is_some_and(|session| session.user_id == *user))
}

impl Client {
    /// The accounts of this server next to the first one, from the keychain.
    pub fn other_accounts(&self) -> Result<Vec<KnownAccount>> {
        read_list(self.options())
    }

    /// Makes sure that the account of this client is found again. A stop between the two entries of a
    /// sign-in can leave it out of the list.
    pub fn list_account(&self) -> Result<()> {
        let AccountSlot::Of(user) = self.slot() else {
            return Ok(());
        };
        let Some(account) = self.account()? else {
            return Ok(());
        };
        change_list(self.options(), |list| {
            match list.iter_mut().find(|known| known.user_id == *user) {
                Some(known) => known.email = account.email,
                None => list.push(KnownAccount {
                    user_id: user.clone(),
                    email: account.email,
                }),
            }
        })
    }

    pub(crate) fn unlist_account(&self) -> Result<()> {
        let AccountSlot::Of(user) = self.slot() else {
            return Ok(());
        };
        change_list(self.options(), |list| {
            list.retain(|known| known.user_id != *user)
        })
    }

    /// Gives the account of a new sign-in its slot, unless it is signed in on this computer already.
    pub(crate) fn keep_apart(&self, stored: Stored) -> Result<Account> {
        let Some(session) = &stored.session else {
            return Err(Error::SignedOut);
        };
        let account = session.account();
        let user = &account.user_id;
        let (server, secrets) = (self.server(), &*self.options().secrets);
        let own = AccountSlot::Of(user.clone());
        let is_known = |slot: &AccountSlot| is_signed_in(secrets, slot.entry(server), user);
        let kept = is_known(&AccountSlot::First).and_then(|is_first| {
            if is_first || is_known(&own)? {
                self.end(stored.clone());
            } else if let Some(entry) = own.entry(server) {
                stored.save(secrets, &entry)?;
            }
            Ok(is_first)
        });
        let is_first = kept.inspect_err(|_| self.end(stored.clone()))?;
        if !is_first {
            Self::with_slot(self.options().clone(), own).list_account()?;
        }
        Ok(account)
    }

    /// Tells the server that a session is over that this computer does not keep.
    pub(crate) fn end(&self, stored: Stored) {
        let client = Self::with_slot(self.options().clone(), AccountSlot::New);
        let ended = client
            .update_stored(|own| *own = stored)
            .and_then(|()| client.sign_out(false));
        if let Err(error) = ended {
            log::warn!("the server keeps a session that nobody uses: {error}");
        }
    }
}
