use language::tr;
use std::str::FromStr;

use serde::Serialize;
use sync::{
    InviteKey,
    wire::{InvitePreview, RemoteVault, VaultInvite, parse_invites, parse_vault},
};
use thiserror::Error;
use url::Url;

use crate::{
    Client, Method, Result, ServerUrl,
    client::{Call, segment},
};
use secrets::Secret;

/// What an invitation link has besides the server: who holds these two is invited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteSecrets {
    pub token: Secret,
    /// Opens the vault. It never reaches the server.
    pub key: Option<InviteKey>,
}

/// The link that a member copies or that the server sends by email.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteLink {
    pub server: ServerUrl,
    pub secrets: InviteSecrets,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum InvalidInviteLink {
    #[error("{}", tr!("this is not an invitation link"))]
    NotAnInvitation,
    #[error("{}", tr!("a part of the link is missing. Copy the whole link again"))]
    Damaged,
}

impl InviteSecrets {
    /// `fragment` is what comes after the `#` of the link.
    pub fn parse(token: &str, fragment: Option<&str>) -> Result<Self, InvalidInviteLink> {
        if token.is_empty() || token.contains('/') {
            return Err(InvalidInviteLink::NotAnInvitation);
        }
        let mut parts = fragment.unwrap_or_default().split('&');
        let key = parts.find_map(|part| part.strip_prefix("k="));
        let key = key.map(InviteKey::from_base64url).transpose();
        Ok(Self {
            token: Secret::new(token.to_owned()),
            key: key.map_err(|_| InvalidInviteLink::Damaged)?,
        })
    }
}

impl FromStr for InviteLink {
    type Err = InvalidInviteLink;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const NOT_ONE: InvalidInviteLink = InvalidInviteLink::NotAnInvitation;
        let mut url = Url::parse(text.trim()).map_err(|_| NOT_ONE)?;
        let path = url.path().to_owned();
        let (server, token) = path.rsplit_once("/invite/").ok_or(NOT_ONE)?;
        let secrets = InviteSecrets::parse(token, url.fragment())?;
        url.set_fragment(None);
        url.set_query(None);
        url.set_path(server);
        let server = url.as_str().parse().map_err(|_| NOT_ONE)?;
        Ok(Self { server, secrets })
    }
}

/// A vault that this account joined just now.
#[derive(Debug)]
pub struct Joined {
    pub vault: RemoteVault,
    /// Whether the key of the link opened the vault. The invitation is used up either way. After an
    /// error, or without a key in the link, a member has to share the key.
    pub key: Option<Result<()>>,
}

impl Client {
    /// The invitations of this account that wait for an answer.
    pub fn invites(&self) -> Result<Vec<VaultInvite>> {
        let call = Call::new(Method::Get, "/vaults/v1/invites");
        Ok(parse_invites(&self.read(call)?)?)
    }

    /// What a link invites to. It needs no account.
    pub fn preview_invite(&self, token: &Secret) -> Result<InvitePreview> {
        let path = format!("/invites/v1/{}", segment(token.expose()));
        let call = Call::new(Method::Get, path).without_session();
        Ok(InvitePreview::parse(&self.read(call)?)?)
    }

    /// Ends the invitation of a link. The server tells the person who sent it.
    pub fn decline_invite(&self, token: &Secret) -> Result<()> {
        let path = format!("/invite/{}/decline", segment(token.expose()));
        self.run(Call::new(Method::Post, path).without_session())
    }

    pub fn accept_invite(&self, invite_id: &str) -> Result<RemoteVault> {
        #[derive(Serialize)]
        struct Body<'a> {
            invite_id: &'a str,
        }
        self.accept(&Body { invite_id })
    }

    /// Accepts an invitation link. An account whose keys are locked is refused before the server
    /// uses up an invitation to a private vault.
    pub fn accept_invite_link(&self, link: &InviteSecrets) -> Result<Joined> {
        #[derive(Serialize)]
        struct Body<'a> {
            token: &'a Secret,
        }
        if link.key.is_some() {
            self.identity()?;
        }
        let vault = self.accept(&Body { token: &link.token })?;
        let keys = link.key.as_ref().zip(vault.encrypted_vault_key.as_ref());
        let key = keys
            .map(|(link_key, wrapped)| self.keep_vault_key(&vault.id, &link_key.unwrap(wrapped)?));
        Ok(Joined { vault, key })
    }

    fn accept(&self, body: &impl Serialize) -> Result<RemoteVault> {
        let call = Call::new(Method::Post, "/vaults/v1/invites/accept").json(body);
        Ok(parse_vault(&self.read(call)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    #[test]
    fn a_link_names_the_server_and_hides_its_secrets() {
        let text = format!(" https://example.org/sync/invite/abc-1#k={KEY}\n");
        let link: InviteLink = text.parse().unwrap();
        assert_eq!(link.server.as_str(), "https://example.org/sync");
        assert_eq!(link.secrets.token.expose(), "abc-1");
        assert_eq!(*link.secrets.key.as_ref().unwrap().to_base64url(), *KEY);
        let printed = format!("{link:?}");
        assert!(!printed.contains("abc-1") && !printed.contains(KEY));

        let without_key: InviteLink = "https://sync.example/invite/abc".parse().unwrap();
        assert_eq!(without_key.secrets.key, None);
    }

    #[test]
    fn refuses_what_is_no_link_and_a_key_that_was_cut() {
        let cut = format!("https://sync.example/invite/abc#k={}", &KEY[..20]);
        assert_eq!(cut.parse::<InviteLink>(), Err(InvalidInviteLink::Damaged));
        for text in [
            "hello",
            "https://sync.example/invite/",
            "https://sync.example/share/abc",
            "https://sync.example/invite/abc/decline",
            "https://sync.example@evil.example/invite/abc",
            "ftp://sync.example/invite/abc",
        ] {
            assert_eq!(
                text.parse::<InviteLink>(),
                Err(InvalidInviteLink::NotAnInvitation),
                "{text}"
            );
        }
    }
}
