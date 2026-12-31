use serde::Serialize;
use sync::{
    Grant, Group, InviteKey, PathRule, Role, UserId, VaultId, VaultKey, WrappedVaultKey,
    leftover_comment_rules, missing_comment_rules, rule_at,
    wire::{
        EncryptionMode, Listing, SentInvite, VaultSettings, parse_group, parse_path_rule,
        parse_path_rules, parse_sent_invite, parse_vault_settings,
    },
};

use crate::{
    Client, Method, Result,
    client::{Call, segment},
    vaults::vault_path,
};
use secrets::Secret;

/// An invitation to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewInvite {
    /// The caller chooses it, so that asking again after a lost answer does not invite twice.
    pub id: String,
    pub email: String,
    pub role: Role,
    /// What a guest may open. Other roles have none.
    pub grants: Vec<Grant>,
}

/// An invitation that is on its way.
#[derive(Debug)]
pub struct CreatedInvite {
    pub invite: SentInvite,
    /// Opens the vault without waiting for a manager, so it is a secret. The email of the server has
    /// the same link, without the key of an end-to-end encrypted vault.
    pub link: Option<Secret>,
}

/// Only what is set changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SettingsChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_email_domains: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_guests: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_public_links: Option<bool>,
}

/// Only what is set changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GroupChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_ids: Option<Vec<UserId>>,
}

/// What the managers of a vault can change. Everyone else gets [`Error::NoAccess`](crate::Error).
impl Client {
    pub fn invite(
        &self,
        vault: &VaultId,
        key: &VaultKey,
        invite: &NewInvite,
    ) -> Result<CreatedInvite> {
        #[derive(Serialize)]
        struct Body<'a> {
            id: &'a str,
            invitee_email: &'a str,
            role: Role,
            grants: &'a [Grant],
            #[serde(skip_serializing_if = "Option::is_none")]
            encrypted_vault_key: Option<&'a WrappedVaultKey>,
        }
        let link_key = match self.vault(vault)?.encryption_mode {
            EncryptionMode::EndToEnd => Some(InviteKey::generate()?),
            EncryptionMode::Managed => None,
        };
        let wrapped = link_key.as_ref().map(|link| link.wrap(key)).transpose()?;
        let call = Call::new(Method::Post, vault_path(vault, "/invites"))
            .repeatable()
            .json(&Body {
                id: &invite.id,
                invitee_email: &invite.email,
                role: invite.role,
                grants: &invite.grants,
                encrypted_vault_key: wrapped.as_ref(),
            });
        let mut invite = parse_sent_invite(&self.read(call)?)?;
        let is_own_key = invite.encrypted_vault_key.take() == wrapped;
        let link_key = link_key.filter(|_| is_own_key);
        let link = invite.invite_url.take().map(|url| {
            Secret::new(match &link_key {
                Some(link_key) => format!("{url}#k={}", *link_key.to_base64url()),
                None => url,
            })
        });
        Ok(CreatedInvite { invite, link })
    }

    pub fn cancel_invite(&self, vault: &VaultId, invite: &str) -> Result<()> {
        self.delete_at(vault, &format!("/invites/{}", segment(invite)))
    }

    pub fn set_role(&self, vault: &VaultId, member: &UserId, role: Role) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            role: Role,
        }
        let path = format!("/members/{}", segment(member.as_str()));
        let call = Call::new(Method::Patch, vault_path(vault, &path));
        self.run(call.repeatable().json(&Body { role }))
    }

    /// Takes a member out of the vault. Everyone can do that for themselves, except the owner.
    pub fn remove_member(&self, vault: &VaultId, member: &UserId) -> Result<()> {
        self.delete_at(vault, &format!("/members/{}", segment(member.as_str())))
    }

    pub fn create_group(&self, vault: &VaultId, name: &str, members: &[UserId]) -> Result<Group> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
            member_ids: &'a [UserId],
        }
        let call = Call::new(Method::Post, vault_path(vault, "/groups"));
        let call = call.json(&Body {
            name,
            member_ids: members,
        });
        Ok(parse_group(&self.read(call)?)?)
    }

    pub fn change_group(&self, vault: &VaultId, id: &str, change: &GroupChange) -> Result<Group> {
        let path = format!("/groups/{}", segment(id));
        let call = Call::new(Method::Patch, vault_path(vault, &path));
        Ok(parse_group(&self.read(call.repeatable().json(change))?)?)
    }

    /// The access that the group gave goes too.
    pub fn delete_group(&self, vault: &VaultId, id: &str) -> Result<()> {
        self.delete_at(vault, &format!("/groups/{}", segment(id)))
    }

    /// The server takes one request for the overview in a second, and many for the rules alone.
    fn path_rules(&self, vault: &VaultId) -> Result<Listing<PathRule>> {
        let call = Call::new(Method::Get, vault_path(vault, "/access"));
        Ok(parse_path_rules(&self.read(call)?)?)
    }

    /// Changes the rule that the server has for a path now, and the one of its comments. Of the two,
    /// the rule that is stricter meanwhile comes first, so that nobody gets the comments of a note
    /// that they cannot open. Where only the second step fails, [`sync::missing_comment_rules`]
    /// tells the difference.
    pub fn change_path_rule(
        &self,
        vault: &VaultId,
        path: &str,
        change: impl FnOnce(&mut PathRule),
    ) -> Result<()> {
        let before = rule_at(&self.path_rules(vault)?, path)?;
        let mut rule = before.clone();
        change(&mut rule);
        if rule == before {
            return Ok(());
        }
        let comments = rule.for_comments();
        let order = if rule.opens_more_than(&before) {
            [&rule, &comments]
        } else {
            [&comments, &rule]
        };
        order
            .into_iter()
            .try_for_each(|rule| self.put_rule(vault, rule))
    }

    /// Sets the rules of comments in `seen`, from [`sync::missing_comment_rules`], that the server
    /// still lacks. Someone else may be closing a folder right now, comments first, so what appears
    /// only now waits.
    pub fn repair_comment_rules(&self, vault: &VaultId, seen: &[PathRule]) -> Result<()> {
        let missing = missing_comment_rules(&self.overview(vault)?.rules);
        let mut missing = missing.iter().filter(|rule| seen.contains(rule));
        missing.try_for_each(|rule| self.put_rule(vault, rule))
    }

    /// Removes a rule in [`sync::leftover_comment_rules`], unless it is another one meanwhile.
    pub fn remove_leftover_rule(&self, vault: &VaultId, seen: &PathRule) -> Result<()> {
        if leftover_comment_rules(&self.path_rules(vault)?).contains(seen) {
            self.put_rule(vault, &PathRule::none(seen.path.clone()))?;
        }
        Ok(())
    }

    /// Replaces exactly this rule.
    pub fn put_rule(&self, vault: &VaultId, rule: &PathRule) -> Result<()> {
        let call = Call::new(Method::Put, vault_path(vault, "/access"));
        let answer = self.read(call.repeatable().json(rule))?;
        if !answer.is_empty() {
            parse_path_rule(&answer)?;
        }
        Ok(())
    }

    pub fn change_vault(&self, vault: &VaultId, change: &SettingsChange) -> Result<VaultSettings> {
        let call = Call::new(Method::Patch, vault_path(vault, "/"));
        Ok(parse_vault_settings(
            &self.read(call.repeatable().json(change))?,
        )?)
    }

    /// Deleting something that is gone already is fine.
    pub(crate) fn delete_at(&self, vault: &VaultId, path: &str) -> Result<()> {
        let call = Call::new(Method::Delete, vault_path(vault, path));
        match self.run(call.repeatable()) {
            Err(crate::Error::NotFound) => Ok(()),
            done => done,
        }
    }
}
