use serde::Serialize;
use sync::{
    Role, TeamId, UserId, VaultId,
    wire::{
        Listing, Team, TeamInvite, TeamInvitePreview, TeamMember, TeamRole, TeamVault, parse_team,
        parse_team_invite, parse_team_invites, parse_team_members, parse_team_vaults, parse_teams,
    },
};

use crate::{
    Client, Error, Method, Result,
    client::{Call, segment},
    files::TRANSFER_TIMEOUT,
    profile::picture_type,
};
use secrets::Secret;

/// An invitation to a team to send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NewTeamInvite {
    /// The caller chooses it, so that asking again after a lost answer does not invite twice.
    pub id: String,
    #[serde(rename = "invitee_email")]
    pub email: String,
    pub role: TeamRole,
    /// The vaults of the team that open with it. The server has to announce that it can.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vaults: Vec<VaultGrant>,
}

/// What an invitation to a team lets a person do in one of its vaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VaultGrant {
    #[serde(rename = "vault_id")]
    pub vault: VaultId,
    pub role: Role,
}

/// An invitation to a team that is on its way.
#[derive(Debug)]
pub struct CreatedTeamInvite {
    pub invite: TeamInvite,
    /// Lets whoever has it join the team, so it is a secret.
    pub link: Option<Secret>,
}

/// Names an invitation to a team.
#[derive(Clone, Copy, Debug, Serialize)]
pub enum TeamInviteKey<'a> {
    /// One of [`Client::team_invites`], which are for the email of the account.
    #[serde(rename = "invite_id")]
    Id(&'a str),
    /// The secret of a link. Any account may use it.
    #[serde(rename = "token")]
    Token(&'a Secret),
}

impl Client {
    pub fn teams(&self) -> Result<Listing<Team>> {
        Ok(parse_teams(
            &self.read(Call::new(Method::Get, "/teams/v1/"))?,
        )?)
    }

    /// Asking again after a lost answer creates a second team.
    pub fn create_team(&self, name: &str) -> Result<Team> {
        let call = Call::new(Method::Post, "/teams/v1/").json(&Name { name });
        Ok(parse_team(&self.read(call)?)?)
    }

    pub fn rename_team(&self, team: &TeamId, name: &str) -> Result<Team> {
        let call = Call::new(Method::Patch, team_path(team, "/")).repeatable();
        Ok(parse_team(&self.read(call.json(&Name { name }))?)?)
    }

    /// Takes a PNG, JPEG, GIF or WebP file. [`Client::photo`] reads the picture again.
    pub fn set_team_image(&self, team: &TeamId, bytes: Vec<u8>) -> Result<Team> {
        let kind = picture_type(&bytes).ok_or(Error::UnknownPicture)?;
        let mut call = Call::new(Method::Put, team_path(team, "/image"))
            .repeatable()
            .timeout(TRANSFER_TIMEOUT)
            .header("Content-Type", kind);
        call.body = Some(bytes.into());
        Ok(parse_team(&self.read(call)?)?)
    }

    pub fn remove_team_image(&self, team: &TeamId) -> Result<()> {
        self.run(Call::new(Method::Delete, team_path(team, "/image")).repeatable())
    }

    /// The vaults of the team stay and become personal vaults of their owners.
    pub fn delete_team(&self, team: &TeamId) -> Result<()> {
        self.run(Call::new(Method::Delete, team_path(team, "/")).repeatable())
    }

    pub fn team_members(&self, team: &TeamId) -> Result<Listing<TeamMember>> {
        let call = Call::new(Method::Get, team_path(team, "/members/"));
        Ok(parse_team_members(&self.read(call)?)?)
    }

    /// Only the owner of the team can.
    pub fn set_team_role(&self, team: &TeamId, member: &UserId, role: TeamRole) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            role: TeamRole,
        }
        let call = Call::new(Method::Patch, team_member_path(team, member)).repeatable();
        self.run(call.json(&Body { role }))
    }

    /// Takes a person out of the team and of all its vaults. The owner of the team gets the vaults
    /// that were theirs. Everyone can do that for themselves, except the owner.
    pub fn remove_team_member(&self, team: &TeamId, member: &UserId) -> Result<()> {
        self.run(Call::new(Method::Delete, team_member_path(team, member)).repeatable())
    }

    /// The vaults of the team that the caller is in, and all of them for a manager of the team.
    pub fn team_vaults(&self, team: &TeamId) -> Result<Listing<TeamVault>> {
        let call = Call::new(Method::Get, team_path(team, "/vaults/"));
        Ok(parse_team_vaults(&self.read(call)?)?)
    }

    /// All vaults of the team, each with the people who are in it. Only managers of the team can ask.
    pub fn team_vaults_with_members(&self, team: &TeamId) -> Result<Listing<TeamVault>> {
        let path = team_path(team, "/vaults/?include=members");
        Ok(parse_team_vaults(
            &self.read(Call::new(Method::Get, path))?,
        )?)
    }

    /// Puts a person of the team in one of its vaults. An end-to-end encrypted vault opens for them
    /// once a member shares the key.
    pub fn add_to_team_vault(
        &self,
        team: &TeamId,
        vault: &VaultId,
        member: &UserId,
        role: Role,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            user_id: &'a UserId,
            role: Role,
        }
        let path = format!("/vaults/{}/members", segment(vault.as_str()));
        let call = Call::new(Method::Post, team_path(team, &path));
        self.run(call.json(&Body {
            user_id: member,
            role,
        }))
    }

    /// Changes what a person may do in a vault of the team, also when the caller is not in it. Nobody
    /// can do that to the owner of the vault.
    pub fn set_team_vault_role(
        &self,
        team: &TeamId,
        vault: &VaultId,
        member: &UserId,
        role: Role,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body {
            role: Role,
        }
        let path = team_vault_member_path(team, vault, member);
        self.run(
            Call::new(Method::Patch, path)
                .repeatable()
                .json(&Body { role }),
        )
    }

    /// Takes a person out of a vault of the team. They stay in the team.
    pub fn remove_from_team_vault(
        &self,
        team: &TeamId,
        vault: &VaultId,
        member: &UserId,
    ) -> Result<()> {
        let path = team_vault_member_path(team, vault, member);
        self.run(Call::new(Method::Delete, path).repeatable())
    }

    pub fn invite_to_team(
        &self,
        team: &TeamId,
        invite: &NewTeamInvite,
    ) -> Result<CreatedTeamInvite> {
        let call = Call::new(Method::Post, team_path(team, "/invites/")).repeatable();
        let mut invite = parse_team_invite(&self.read(call.json(invite))?)?;
        let link = invite.invite_url.take().map(Secret::new);
        Ok(CreatedTeamInvite { invite, link })
    }

    /// The invitations that nobody accepted yet. Only managers of the team can ask.
    pub fn sent_team_invites(&self, team: &TeamId) -> Result<Listing<TeamInvite>> {
        let call = Call::new(Method::Get, team_path(team, "/invites/"));
        Ok(parse_team_invites(&self.read(call)?)?)
    }

    pub fn cancel_team_invite(&self, team: &TeamId, invite: &str) -> Result<()> {
        let path = team_path(team, &format!("/invites/{}", segment(invite)));
        self.run(Call::new(Method::Delete, path).repeatable())
    }

    /// The teams that wait for an answer of this account. Until its email is confirmed there are
    /// none.
    pub fn team_invites(&self) -> Result<Listing<TeamInvite>> {
        let call = Call::new(Method::Get, "/teams/v1/invites");
        Ok(parse_team_invites(&self.read(call)?)?)
    }

    /// What a link invites to. It needs no account.
    pub fn preview_team_invite(&self, token: &Secret) -> Result<TeamInvitePreview> {
        let path = format!("/team-invites/v1/{}", segment(token.expose()));
        let call = Call::new(Method::Get, path).without_session();
        Ok(TeamInvitePreview::parse(&self.read(call)?)?)
    }

    pub fn accept_team_invite(&self, invite: TeamInviteKey) -> Result<Team> {
        let call = Call::new(Method::Post, "/teams/v1/invites/accept").json(&invite);
        Ok(parse_team(&self.read(call)?)?)
    }

    /// Ends the invitation. The server tells the person who sent it.
    pub fn decline_team_invite(&self, invite: TeamInviteKey) -> Result<()> {
        self.run(Call::new(Method::Post, "/teams/v1/invites/decline").json(&invite))
    }
}

#[derive(Serialize)]
struct Name<'a> {
    name: &'a str,
}

fn team_path(team: &TeamId, rest: &str) -> String {
    format!("/teams/v1/{}{rest}", segment(team.as_str()))
}

fn team_member_path(team: &TeamId, member: &UserId) -> String {
    team_path(team, &format!("/members/{}", segment(member.as_str())))
}

fn team_vault_member_path(team: &TeamId, vault: &VaultId, member: &UserId) -> String {
    let (vault, member) = (segment(vault.as_str()), segment(member.as_str()));
    team_path(team, &format!("/vaults/{vault}/members/{member}"))
}
