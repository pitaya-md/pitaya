use language::tr;
use std::{str::FromStr, time::SystemTime};

use jiff::Timestamp;
use serde::Serialize;
use sync::{
    ShareKey, SyncPath, UserId, VaultKey, WrappedShareKey,
    wire::{NoteShare, parse_note_share, parse_note_shares},
};

use thiserror::Error;
use url::Url;

use crate::{
    Client, Error, Method, Result, ServerUrl, VaultFiles,
    client::{Call, MAX_JSON, segment},
    compression::{compressed, decompressed},
    files::TRANSFER_TIMEOUT,
};
use secrets::Secret;

/// A note that everyone with its link can read, without an account.
#[derive(Clone, Debug)]
pub struct PublicLink {
    pub id: String,
    pub path: String,
    /// It has the key to the page, so it is a secret. Missing when this version cannot open that key.
    pub link: Option<Secret>,
    /// Who published the note first. Missing when the server does not say.
    pub created_by: Option<UserId>,
    pub expires_at: Option<Timestamp>,
    pub updated_at: Option<SystemTime>,
}

/// What the server says about the public links of a vault.
#[derive(Clone, Debug, Default)]
pub struct PublicLinks {
    pub links: Vec<PublicLink>,
    /// The notes with a link that this version of the app does not understand. Empty when even the
    /// name of the note is missing.
    pub unreadable: Vec<String>,
}

impl PublicLink {
    fn new(share: NoteShare, key: &VaultKey) -> Self {
        let link = match ShareKey::unwrap(&share.wrapped_key, key) {
            Ok(key) => Some(link(&share.url, &key)),
            Err(error) => {
                log::warn!("the key of a public link does not open: {error}");
                None
            }
        };
        let time = |text: Option<String>| text?.parse::<Timestamp>().ok();
        Self {
            id: share.id,
            path: share.file_path,
            link,
            created_by: share.created_by.filter(|id| !id.as_str().is_empty()),
            expires_at: time(share.expires_at),
            updated_at: time(share.updated_at).map(SystemTime::from),
        }
    }
}

fn link(url: &str, key: &ShareKey) -> Secret {
    Secret::new(format!("{url}#k={}", *key.to_base64url()))
}

/// The link to a page that someone else put on the web.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedPageLink {
    pub server: ServerUrl,
    id: String,
    /// It never reaches the server.
    key: ShareKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum InvalidPageLink {
    #[error("{}", tr!("this is not the link of a public note"))]
    NotAPage,
    #[error("{}", tr!("a part of the link is missing. Copy the whole link again"))]
    Damaged,
}

impl SharedPageLink {
    /// `fragment` is what comes after the `#` of the link.
    pub fn new(
        server: ServerUrl,
        id: &str,
        fragment: Option<&str>,
    ) -> Result<Self, InvalidPageLink> {
        if id.is_empty() || id.contains('/') {
            return Err(InvalidPageLink::NotAPage);
        }
        let mut parts = fragment.unwrap_or_default().split('&');
        let key = parts.find_map(|part| part.strip_prefix("k="));
        let key = key.and_then(|key| ShareKey::from_base64url(key).ok());
        Ok(Self {
            server,
            id: id.to_owned(),
            key: key.ok_or(InvalidPageLink::Damaged)?,
        })
    }
}

impl FromStr for SharedPageLink {
    type Err = InvalidPageLink;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const NOT_ONE: InvalidPageLink = InvalidPageLink::NotAPage;
        let mut url = Url::parse(text.trim()).map_err(|_| NOT_ONE)?;
        let fragment = url.fragment().map(str::to_owned);
        let path = url.path().to_owned();
        let (server, id) = path.rsplit_once("/s/").ok_or(NOT_ONE)?;
        url.set_fragment(None);
        url.set_query(None);
        url.set_path(server);
        let server = url.as_str().parse().map_err(|_| NOT_ONE)?;
        Self::new(server, id, fragment.as_deref())
    }
}

impl Client {
    /// The page behind a link of someone else, who wrote all of it. The server does not learn who
    /// asks.
    pub fn shared_page(&self, link: &SharedPageLink) -> Result<Vec<u8>> {
        let call = Call::new(Method::Get, format!("/share/v1/{}", segment(&link.id)));
        let sealed = self.read(call.anonymous().timeout(TRANSFER_TIMEOUT))?;
        decompressed(&link.key.open(&sealed)?, MAX_JSON)
    }
}

/// The notes of the vault that are on the web.
impl VaultFiles {
    pub fn public_links(&self) -> Result<PublicLinks> {
        let shares = parse_note_shares(&self.client.read(Call::new(Method::Get, self.shares()))?)?;
        let unreadable = shares.rejected.into_iter().map(|rejected| {
            log::warn!("cannot read a public link: {}", rejected.reason);
            rejected.key
        });
        let unreadable = unreadable.collect();
        let links = shares.items.into_iter().filter(is_published);
        let links = links.map(|share| PublicLink::new(share, &self.key));
        Ok(PublicLinks {
            links: links.collect(),
            unreadable,
        })
    }

    /// Puts a note on the web. `page` is what the page of the server reads. The server gets it
    /// encrypted with a key that only the link has.
    pub fn publish(
        &self,
        path: &SyncPath,
        page: &[u8],
        expires_at: Option<Timestamp>,
    ) -> Result<PublicLink> {
        #[derive(Serialize)]
        struct Body<'a> {
            file_path: &'a str,
            wrapped_key: &'a WrappedShareKey,
            expires_at: Option<String>,
        }
        let own_key = ShareKey::generate()?.wrap(&self.key)?;
        let call = Call::new(Method::Post, self.shares()).repeatable();
        let call = call.json(&Body {
            file_path: path.as_str(),
            wrapped_key: &own_key,
            expires_at: expires_at.map(|at| at.to_string()),
        });
        let share = parse_note_share(&self.client.read(call)?)?;
        let key = ShareKey::unwrap(&share.wrapped_key, &self.key)?;
        match self.put_page(&share.id, &key, page) {
            Ok(share) => Ok(PublicLink::new(share, &self.key)),
            Err(error) => {
                if share.wrapped_key == own_key
                    && let Err(error) = self.stop_publishing(&share.id)
                {
                    log::warn!("a public link without a page stays on the server: {error}");
                }
                Err(error)
            }
        }
    }

    /// The page that everyone sees who has the link.
    pub fn published_page(&self, link: &PublicLink) -> Result<Vec<u8>> {
        let sealed = self.client.read(page_call(&link.id))?;
        decompressed(&page_key(link)?.open(&sealed)?, MAX_JSON)
    }

    /// Whether someone with the link still sees a page.
    pub fn has_page(&self, id: &str) -> Result<bool> {
        match self.client.run(page_call(id)) {
            Ok(_) => Ok(true),
            Err(Error::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Replaces the page of a link. It fails with [`Error::NotFound`] when someone stopped
    /// publishing the note meanwhile, or when the link went to another name with its note, so that
    /// it never gets the text of a note that took the old name.
    pub fn publish_again(&self, link: &PublicLink, page: &[u8]) -> Result<PublicLink> {
        let key = page_key(link)?;
        let links = self.public_links()?.links;
        let is_same = |known: &PublicLink| known.id == link.id && known.path == link.path;
        if !links.iter().any(is_same) {
            return Err(Error::NotFound);
        }
        let share = self.put_page(&link.id, &key, page)?;
        Ok(PublicLink::new(share, &self.key))
    }

    /// Changes until when the link works. Without a time it works until someone stops it.
    pub fn set_link_expiry(&self, id: &str, at: Option<Timestamp>) -> Result<PublicLink> {
        #[derive(Serialize)]
        struct Body {
            expires_at: Option<String>,
        }
        let call = Call::new(Method::Patch, self.share(id)).repeatable();
        let call = call.json(&Body {
            expires_at: at.map(|at| at.to_string()),
        });
        let share = parse_note_share(&self.client.read(call)?)?;
        Ok(PublicLink::new(share, &self.key))
    }

    /// The link stops working for everyone. Another one for the same note has another address.
    pub fn stop_publishing(&self, id: &str) -> Result<()> {
        let call = Call::new(Method::Delete, self.share(id)).repeatable();
        match self.client.run(call) {
            Err(Error::NotFound) => Ok(()),
            done => done,
        }
    }

    fn put_page(&self, id: &str, key: &ShareKey, page: &[u8]) -> Result<NoteShare> {
        let sealed = key.seal(&compressed(page))?;
        let path = format!("{}/content", self.share(id));
        let mut call = Call::new(Method::Put, path)
            .repeatable()
            .timeout(TRANSFER_TIMEOUT)
            .header("Content-Type", "application/octet-stream");
        call.body = Some(sealed.into());
        Ok(parse_note_share(&self.client.read(call)?)?)
    }

    fn shares(&self) -> String {
        self.path("/shares/")
    }

    fn share(&self, id: &str) -> String {
        self.path(&format!("/shares/{}", segment(id)))
    }
}

fn page_call(id: &str) -> Call {
    let call = Call::new(Method::Get, format!("/share/v1/{}", segment(id)));
    call.without_session().timeout(TRANSFER_TIMEOUT)
}

fn page_key(link: &PublicLink) -> Result<ShareKey> {
    let shown = link.link.as_ref().ok_or(sync::CryptoError::Rejected)?;
    let (_, key) = shown.expose().split_once("#k=").unwrap_or_default();
    Ok(ShareKey::from_base64url(key).map_err(|_| sync::CryptoError::Rejected)?)
}

fn is_published(share: &NoteShare) -> bool {
    share.revision > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    #[test]
    fn a_link_to_a_page_names_the_server_and_hides_its_key() {
        let text = format!(" https://example.org/sync/s/abc-1#k={KEY}\n");
        let link: SharedPageLink = text.parse().unwrap();
        assert_eq!(link.server.as_str(), "https://example.org/sync");
        assert_eq!(link.id, "abc-1");
        assert!(!format!("{link:?}").contains(KEY));

        for damaged in ["https://a.example/s/abc", "https://a.example/s/abc#k=AAEC"] {
            let link = damaged.parse::<SharedPageLink>();
            assert_eq!(link, Err(InvalidPageLink::Damaged));
        }
        for other in [
            "hello",
            "https://a.example/s/",
            "https://a.example/invite/abc",
            "https://a.example@b.example/s/abc",
            "ftp://a.example/s/abc",
        ] {
            let link = other.parse::<SharedPageLink>();
            assert_eq!(link, Err(InvalidPageLink::NotAPage), "{other}");
        }
    }
}
