//! Shares the key of the vault with new members.

use std::{sync::Arc, time::Duration};

use sync::{
    PublicKey, UserId,
    wire::{Member, VaultOverview},
};

use crate::{Engine, error::Result};

const SHARE_AGAIN: Duration = Duration::from_secs(10 * 60);

/// The public key of a member as this device first saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberKey {
    pub fingerprint: String,
    /// Another key that the server names since then, which nobody looked at yet.
    pub offered: Option<String>,
}

/// The server names another key for a member. It may be a new password or a server that lies, so the
/// member gets no access until a person compared the fingerprints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedKey {
    pub member: UserId,
    pub known: String,
    pub offered: String,
}

impl Engine {
    /// Takes note of who shares the vault, and lets in the new members where this account manages
    /// it. A member whose key cannot be shared now is tried again with the next overview. Files sync
    /// whether this works or not.
    pub(crate) fn meet_members(&mut self, overview: VaultOverview) {
        if overview.role.is_manager()
            && let Err(error) = self.let_in(&overview)
        {
            log::error!("could not let in the new members: {error}");
        }
        let members = &overview.members.items;
        let is_member = |id: &UserId| members.iter().any(|known| known.user_id == *id);
        self.shared_keys.retain(|id, _| is_member(id));
        match self.store.changed_member_keys() {
            Ok(changed) => {
                self.changed_keys = changed;
                self.changed_keys
                    .retain(|changed| is_member(&changed.member));
            }
            Err(error) => log::error!("cannot tell whose key changed: {error}"),
        }
        let known = self.overview.as_ref();
        if known.is_some_and(|known| known.storage_quota != overview.storage_quota) {
            self.has_new_space = true;
        }
        if self.overview.as_deref() != Some(&overview) {
            self.overview = Some(Arc::new(overview));
        }
    }

    fn let_in(&mut self, overview: &VaultOverview) -> Result<()> {
        let own = self
            .files
            .client()
            .account()?
            .map(|account| account.user_id);
        for member in &overview.members.items {
            if Some(&member.user_id) != own.as_ref()
                && let Some(key) = &member.public_key
            {
                self.meet(member, key)?;
            }
        }
        Ok(())
    }

    /// Whether this device gave a member the key a moment ago. A server that forgets it must not make
    /// the engine repeat that without a pause.
    fn has_just_shared(&self, member: &UserId, key: &PublicKey) -> bool {
        self.shared_keys
            .get(member)
            .is_some_and(|(shared, at)| shared == key && *at + SHARE_AGAIN > self.now())
    }

    fn meet(&mut self, member: &Member, key: &PublicKey) -> Result<()> {
        let fingerprint = key.fingerprint().to_string();
        let id = &member.user_id;
        let known = self.store.member_key(id)?;
        let is_known = known
            .as_ref()
            .is_none_or(|known| known.fingerprint == fingerprint);
        let seen = match &known {
            Some(known) if !is_known => MemberKey {
                fingerprint: known.fingerprint.clone(),
                offered: Some(fingerprint),
            },
            _ => MemberKey {
                fingerprint,
                offered: None,
            },
        };
        if known.as_ref() != Some(&seen) {
            self.store.set_member_key(id, &seen)?;
        }
        if !is_known {
            log::warn!("the key of member {id} is not the one that this device knows");
        } else if member.has_key {
            self.shared_keys.remove(id);
        } else if !self.has_just_shared(id, key) {
            match self.files.share_key(id, key) {
                Ok(()) => {
                    log::info!("shared the key of the vault with member {id}");
                    self.access_due = self.now();
                    self.shared_keys.insert(id.clone(), (*key, self.access_due));
                }
                Err(error) => log::warn!("member {id} does not have the vault key yet: {error}"),
            }
        }
        Ok(())
    }

    /// Accepts the other key of a member after a person compared its fingerprint, and shares the key
    /// of the vault with it.
    pub fn trust_key(&mut self, member: &UserId, fingerprint: &str) -> Result<()> {
        let known = self.store.member_key(member)?;
        if known.is_some_and(|known| known.offered.as_deref() == Some(fingerprint)) {
            let trusted = MemberKey {
                fingerprint: fingerprint.to_owned(),
                offered: None,
            };
            self.store.set_member_key(member, &trusted)?;
        }
        self.people_changed();
        Ok(())
    }

    /// The server said that someone joined or left, or may do something else now.
    pub fn people_changed(&mut self) {
        self.forget_access();
        self.server_changed();
    }
}
