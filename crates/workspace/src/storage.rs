use std::path::Path;

use vault::{
    Error, Note, OutsideFile, RecoveredId, Revision, Saved, Vault, VaultPath, VersionReason,
};

use crate::held_texts::{HeldId, HeldTexts};

/// Where the text of a document is, and where it goes when it cannot be saved there.
#[derive(Clone)]
pub(crate) struct Storage {
    place: Place,
    held: Option<HeldTexts>,
}

#[derive(Clone)]
enum Place {
    Vault(Vault),
    /// A file that is in no vault. It has no history and no drafts next to it.
    Outside(OutsideFile),
}

#[derive(Clone, Debug)]
pub(crate) enum DraftId {
    Recovered(RecoveredId),
    Held(HeldId),
}

impl Storage {
    pub fn of_vault(vault: Vault, held: Option<HeldTexts>) -> Self {
        Self {
            place: Place::Vault(vault),
            held,
        }
    }

    pub fn of_file(file: OutsideFile, held: Option<HeldTexts>) -> Self {
        Self {
            place: Place::Outside(file),
            held,
        }
    }

    /// Where the file is when it is in no vault.
    pub fn outside(&self) -> Option<&Path> {
        match &self.place {
            Place::Vault(_) => None,
            Place::Outside(file) => Some(file.location()),
        }
    }

    pub fn may_write(&self, path: &VaultPath) -> bool {
        match &self.place {
            Place::Vault(vault) => vault.may_write(path),
            Place::Outside(file) => file.is_writable(),
        }
    }

    pub fn read(&self, path: &VaultPath) -> Result<Note, Error> {
        match &self.place {
            Place::Vault(vault) => vault.read(path),
            Place::Outside(file) => file.read(),
        }
    }

    pub fn save_typing(
        &self,
        path: &VaultPath,
        base: Revision,
        text: &str,
    ) -> Result<Saved, Error> {
        match &self.place {
            Place::Vault(vault) => vault.save_typing(path, base, text),
            Place::Outside(file) => self.save_outside(file, base, text),
        }
    }

    /// The text stays with the data of the app while the file could lose it.
    fn save_outside(&self, file: &OutsideFile, base: Revision, text: &str) -> Result<Saved, Error> {
        let held = self.held.as_ref().ok_or(Error::Closed);
        let saved = file.save(base, text, || {
            held?.keep_while_writing(file.name(), base, text.to_owned())
        });
        if let Some(held) = self.held.as_ref().filter(|_| !file.is_broken())
            && let Err(error) = held.discard_written()
        {
            log::warn!("the kept text of {} stays: {error}", file.name());
        }
        saved
    }

    pub fn create(&self, path: &VaultPath, text: &str) -> Result<Saved, Error> {
        match &self.place {
            Place::Vault(vault) => vault.create(path, text),
            Place::Outside(file) => file.create(text),
        }
    }

    /// Keeps the text that another program has replaced.
    pub fn keep_version(&self, path: &VaultPath, text: &str) {
        if let Place::Vault(vault) = &self.place
            && let Err(error) = vault.keep_version(path, text, VersionReason::External)
        {
            log::warn!("no version of {path} was kept: {error}");
        }
    }

    /// Saves the text as a new note next to the one at `path`, or over the `previous` copy.
    pub fn save_copy(
        &self,
        path: &VaultPath,
        previous: Option<Saved>,
        text: &str,
    ) -> Result<Saved, Error> {
        if let Some(previous) = previous {
            let saved = match &self.place {
                Place::Vault(vault) => vault.save_typing(&previous.path, previous.revision, text),
                Place::Outside(file) => {
                    self.save_outside(&file.beside(&previous.path), previous.revision, text)
                }
            };
            match saved {
                Err(Error::Conflict { .. } | Error::NotFound(_)) => {}
                saved => return saved,
            }
        }
        match &self.place {
            Place::Vault(vault) => {
                let draft = vault.keep_draft(path, None, text)?;
                vault.restore_recovered(&draft, path)
            }
            Place::Outside(file) => file.create_copy(text),
        }
    }

    /// Keeps a text that cannot be saved. `base` is what it may replace in the note.
    pub fn keep(
        &self,
        path: &VaultPath,
        previous: Option<&DraftId>,
        base: Option<Revision>,
        text: String,
    ) -> Result<DraftId, Error> {
        let (recovered, held) = match previous {
            Some(DraftId::Recovered(id)) => (Some(id), None),
            Some(DraftId::Held(id)) => (None, Some(id)),
            None => (None, None),
        };
        let refused = match &self.place {
            Place::Outside(_) => Error::Closed,
            Place::Vault(vault) => match vault.keep_draft(path, recovered, &text) {
                Err(error) => error,
                Ok(kept) => {
                    if let Some(held) = held {
                        held.discard()?;
                    }
                    return Ok(DraftId::Recovered(kept));
                }
            },
        };
        let texts = self.held.as_ref().ok_or(refused)?;
        texts.keep(path, held, base, text).map(DraftId::Held)
    }

    pub fn discard(&self, id: &DraftId) -> Result<(), Error> {
        match (id, &self.place) {
            (DraftId::Recovered(id), Place::Vault(vault)) => vault.discard_recovered(id),
            (DraftId::Recovered(_), Place::Outside(_)) => Ok(()),
            (DraftId::Held(id), _) => id.discard(),
        }
    }
}
