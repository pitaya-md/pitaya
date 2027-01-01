use secrets::Secret;
use sync::{
    Group, UserId, VaultId,
    wire::{self, SentInvite, VaultOverview},
};

use crate::{CoreError, InviteRole, Server, server::role_name};

/// Who shares a vault, and who was asked to.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VaultPeople {
    pub members: Vec<VaultMember>,
    pub groups: Vec<MemberGroup>,
    /// Only for those who manage the vault.
    pub invites: Vec<PendingInvite>,
    pub presence: Vec<NotePresence>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VaultMember {
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    /// A whole address, which everyone may read.
    pub avatar_url: Option<String>,
    /// As the server calls it, such as `owner`.
    pub role: String,
    pub joined_at: Option<String>,
}

/// Members who get access together.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MemberGroup {
    pub id: String,
    pub name: String,
    pub member_ids: Vec<String>,
}

/// An invitation that nobody accepted yet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PendingInvite {
    pub id: String,
    pub email: String,
    pub role: String,
    pub expires_at: Option<String>,
}

/// Someone who has a note open for live editing, maybe this account on another device.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NotePresence {
    pub user_id: String,
    pub path: String,
    pub can_write: bool,
}

/// What an invitation link shows to anyone who has it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct InvitePreview {
    pub vault_name: String,
    pub inviter_name: Option<String>,
    pub role: String,
}

#[uniffi::export]
impl Server {
    pub fn vault_people(&self, vault: String) -> Result<VaultPeople, CoreError> {
        let overview = self.client.overview(&VaultId::new(vault))?;
        Ok(VaultPeople::new(overview, &self.address()))
    }

    pub fn set_member_role(
        &self,
        vault: String,
        member: String,
        role: InviteRole,
    ) -> Result<(), CoreError> {
        let (vault, member) = (VaultId::new(vault), UserId::new(member));
        Ok(self.client.set_role(&vault, &member, role.into())?)
    }

    /// Everyone can take themselves out of a vault, except its owner.
    pub fn remove_member(&self, vault: String, member: String) -> Result<(), CoreError> {
        let (vault, member) = (VaultId::new(vault), UserId::new(member));
        Ok(self.client.remove_member(&vault, &member)?)
    }

    pub fn create_group(&self, vault: String, name: &str) -> Result<MemberGroup, CoreError> {
        let group = self.client.create_group(&VaultId::new(vault), name, &[])?;
        Ok(group.into())
    }

    /// The access that the group gave goes too.
    pub fn delete_group(&self, vault: String, id: &str) -> Result<(), CoreError> {
        Ok(self.client.delete_group(&VaultId::new(vault), id)?)
    }

    pub fn cancel_invite(&self, vault: String, id: &str) -> Result<(), CoreError> {
        Ok(self.client.cancel_invite(&VaultId::new(vault), id)?)
    }

    pub fn preview_invite(&self, token: String) -> Result<InvitePreview, CoreError> {
        let invite = self.client.preview_invite(&Secret::new(token))?;
        Ok(InvitePreview {
            vault_name: invite.vault_name,
            inviter_name: invite.inviter_name,
            role: role_name(invite.role),
        })
    }
}

impl VaultPeople {
    fn new(overview: VaultOverview, server: &str) -> Self {
        let members = overview.members.items.into_iter();
        let groups = overview.groups.items.into_iter();
        let invites = overview.invites.items.into_iter();
        let presence = overview.presence.items.into_iter();
        Self {
            members: members
                .map(|member| VaultMember::new(member, server))
                .collect(),
            groups: groups.map(MemberGroup::from).collect(),
            invites: invites.map(PendingInvite::from).collect(),
            presence: presence.map(NotePresence::from).collect(),
        }
    }
}

impl VaultMember {
    fn new(member: wire::Member, server: &str) -> Self {
        Self {
            user_id: member.user_id.as_str().to_owned(),
            email: member.email,
            display_name: member.display_name,
            avatar_url: member.photo.map(|path| format!("{server}{path}")),
            role: role_name(member.role),
            joined_at: member.joined_at,
        }
    }
}

impl From<Group> for MemberGroup {
    fn from(group: Group) -> Self {
        let members = group.member_ids.iter();
        Self {
            id: group.id,
            name: group.name,
            member_ids: members.map(|id| id.as_str().to_owned()).collect(),
        }
    }
}

impl From<SentInvite> for PendingInvite {
    fn from(invite: SentInvite) -> Self {
        Self {
            id: invite.id,
            email: invite.email,
            role: role_name(invite.role),
            expires_at: invite.expires_at,
        }
    }
}

impl From<wire::Presence> for NotePresence {
    fn from(presence: wire::Presence) -> Self {
        Self {
            user_id: presence.user_id.as_str().to_owned(),
            path: presence.file_path,
            can_write: presence.can_write,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pretty_assertions::assert_eq;
    use sync_client::SystemClock;
    use sync_test_server::TestServer;

    use super::*;
    use crate::{Protection, test_phone::connect};

    const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";

    fn signed_in(server: &TestServer, email: &str) -> Server {
        let phone = connect(server, &Arc::default());
        let page = phone.begin_sign_in(true).unwrap();
        let link = server.browse(&page, email, "a long password").unwrap();
        phone.finish_sign_in(&link).unwrap();
        phone
    }

    #[test]
    fn a_phone_manages_who_shares_a_vault() {
        let server = TestServer::new(Arc::new(SystemClock));
        let phone = signed_in(&server, "ada@example.org");
        let vault = || VAULT.to_owned();
        phone
            .create_vault(vault(), "Team", Protection::Standard)
            .unwrap();
        let invite = |id: &str, email: &str| {
            let role = InviteRole::Viewer;
            let link = phone.invite(vault(), id.to_owned(), email.to_owned(), role, None);
            let link = link.unwrap().unwrap();
            link.rsplit('/').next().unwrap().to_owned()
        };
        let token = invite("first", "bob@example.org");
        invite("second", "eve@example.org");
        let friend = signed_in(&server, "bob@example.org");
        let preview = friend.preview_invite(token.clone()).unwrap();
        assert_eq!(
            (preview.vault_name.as_str(), preview.role.as_str()),
            ("Team", "viewer")
        );
        friend.accept_invite(&token, None).unwrap();

        let people = phone.vault_people(vault()).unwrap();
        let invited: Vec<_> = people.invites.iter().map(|invite| &*invite.email).collect();
        assert_eq!(invited, ["eve@example.org"]);
        phone.cancel_invite(vault(), &people.invites[0].id).unwrap();
        let bob = friend.account().unwrap().unwrap().user_id;
        phone
            .set_member_role(vault(), bob.clone(), InviteRole::Editor)
            .unwrap();
        let group = phone.create_group(vault(), "Writers").unwrap();

        let people = phone.vault_people(vault()).unwrap();
        let roles: Vec<_> = people.members.iter().map(|member| &*member.role).collect();
        assert_eq!(roles, ["owner", "editor"]);
        assert_eq!(people.groups, std::slice::from_ref(&group));
        assert_eq!(people.invites, []);

        phone.delete_group(vault(), &group.id).unwrap();
        friend.remove_member(vault(), bob).unwrap();
        let people = phone.vault_people(vault()).unwrap();
        assert_eq!((people.members.len(), people.groups.len()), (1, 0));
    }
}
