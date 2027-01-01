use secrets::Secret;
use sync::{SyncPath, VaultId};
use sync_client::{PublicLink, SharedPageLink, VaultFiles, VaultKeyAccess};

use crate::{CoreError, Problem, Server};

/// A note of a vault that everyone with its link can read.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PublicNote {
    pub id: String,
    pub path: String,
    /// It opens the note, so it goes into no log. Missing when this version cannot make it.
    pub link: Option<String>,
}

#[uniffi::export]
impl Server {
    pub fn public_notes(&self, vault: String) -> Result<Vec<PublicNote>, CoreError> {
        let links = self.files_of(vault)?.public_links()?.links;
        Ok(links.into_iter().map(Into::into).collect())
    }

    /// Puts a note on the web. `page` is the JSON that the page of the server reads, and the server
    /// gets it encrypted.
    pub fn publish_note(
        &self,
        vault: String,
        path: &str,
        page: String,
    ) -> Result<PublicNote, CoreError> {
        let path: SyncPath = path
            .parse()
            .map_err(|error| CoreError::new(Problem::Vault, &error))?;
        let link = self
            .files_of(vault)?
            .publish(&path, page.as_bytes(), None)?;
        Ok(link.into())
    }

    /// Replaces the page of a note. It fails when somebody stopped publishing it meanwhile.
    pub fn publish_note_again(
        &self,
        vault: String,
        note: PublicNote,
        page: String,
    ) -> Result<PublicNote, CoreError> {
        let link = PublicLink {
            id: note.id,
            path: note.path,
            link: note.link.map(Secret::new),
            created_by: None,
            expires_at: None,
            updated_at: None,
        };
        let link = self
            .files_of(vault)?
            .publish_again(&link, page.as_bytes())?;
        Ok(link.into())
    }

    pub fn stop_publishing(&self, vault: String, id: &str) -> Result<(), CoreError> {
        Ok(self.files_of(vault)?.stop_publishing(id)?)
    }

    /// The page behind the link of someone else, who wrote all of it. `key` never reaches the
    /// server.
    pub fn shared_page(&self, id: &str, key: &str) -> Result<String, CoreError> {
        let fragment = format!("k={key}");
        let link = SharedPageLink::new(self.client.server().clone(), id, Some(&fragment));
        let link = link.map_err(|error| CoreError::new(Problem::Other, &error))?;
        text(self.client.shared_page(&link)?)
    }
}

impl Server {
    pub(crate) fn files_of(&self, vault: String) -> Result<VaultFiles, CoreError> {
        let vault = VaultId::new(vault);
        match self.client.vault_key(&vault)? {
            VaultKeyAccess::Open(key) => Ok(VaultFiles::new(self.client.clone(), vault, key)),
            _ => Err(CoreError::Failed {
                problem: Problem::Other,
                reason: "this device cannot open the vault until someone gives it the key"
                    .to_owned(),
            }),
        }
    }
}

pub(crate) fn text(bytes: Vec<u8>) -> Result<String, CoreError> {
    String::from_utf8(bytes).map_err(|error| CoreError::new(Problem::Other, &error))
}

impl From<PublicLink> for PublicNote {
    fn from(link: PublicLink) -> Self {
        Self {
            id: link.id,
            path: link.path,
            link: link.link.map(|link| link.expose().to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pretty_assertions::assert_eq;
    use sync_client::SystemClock;
    use sync_test_server::TestServer;

    use crate::{
        Protection,
        test_phone::{connect, signed_in},
    };

    const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";

    #[test]
    fn a_note_is_public_until_somebody_stops_it() {
        let server = TestServer::new(Arc::new(SystemClock));
        let phone = signed_in(&server, "ada@example.org", true);
        let visitor = connect(&server, &Arc::default());
        let vault = || VAULT.to_owned();
        phone
            .create_vault(vault(), "Notes", Protection::Standard)
            .unwrap();
        phone
            .files_of(vault())
            .unwrap()
            .upload(&"Plans/Trip.md".parse().unwrap(), b"one", None)
            .unwrap();
        let note = phone
            .publish_note(vault(), "Plans/Trip.md", "one".to_owned())
            .unwrap();
        let open = || {
            let link = note.link.as_deref().unwrap();
            let key = link.split_once("#k=").unwrap().1;
            visitor.shared_page(&note.id, key)
        };
        assert_eq!(open().unwrap(), "one");
        assert!(phone.public_notes(vault()).unwrap() == std::slice::from_ref(&note));

        phone
            .publish_note_again(vault(), note.clone(), "two".to_owned())
            .unwrap();
        assert_eq!(open().unwrap(), "two");

        phone.stop_publishing(vault(), &note.id).unwrap();
        assert!(open().is_err());
        let again = phone.publish_note_again(vault(), note.clone(), "three".to_owned());
        assert!(again.is_err(), "a stopped note went public again");
        assert!(phone.public_notes(vault()).unwrap().is_empty());
    }
}
