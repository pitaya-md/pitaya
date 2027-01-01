use markdown::Patch;
use properties::CollationError;
use vault::{PathError, VaultPath};

use crate::{
    Snapshot, UnwritableLink,
    relink::{FilesChange, Place, Relinking},
};

/// The links of notes that come from another vault into a folder of this one.
pub struct IncomingLinks {
    folder: VaultPath,
    relinking: Relinking,
}

impl IncomingLinks {
    /// `files` are all files of the other vault, by their paths there.
    pub fn new<'a>(
        vault: &Snapshot,
        folder: &VaultPath,
        files: impl IntoIterator<Item = &'a VaultPath>,
    ) -> Result<Self, IncomingError> {
        let mut before = Snapshot::new()?;
        let mut after = vault.clone();
        for file in files {
            let id = after.add_file(&folder.resolve(file.as_str())?);
            before.add_file_as(id, file);
        }
        Ok(Self {
            folder: folder.clone(),
            relinking: Relinking::Files(Box::new(FilesChange { before, after })),
        })
    }

    /// The shortest text for `[[text]]` that leads to an incoming file, as [`Snapshot::link_text`]
    /// gives it once the file is in this vault. `file` has its path in the other vault.
    pub fn link_text(&self, file: &VaultPath) -> Option<String> {
        match &self.relinking {
            Relinking::Files(change) => {
                let path = self.folder.resolve(file.as_str()).ok()?;
                change.after.link_text(&path)
            }
            _ => None,
        }
    }

    /// The change to a note after which its links lead in this vault where they led in the other
    /// one, with the links for which that failed.
    pub fn patch(
        &self,
        note: &VaultPath,
        text: &str,
    ) -> Result<(Patch, Vec<UnwritableLink>), IncomingError> {
        let place = Place {
            before: note,
            after: &self.folder.resolve(note.as_str())?,
        };
        Ok(self.relinking.patch(text, place))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IncomingError {
    #[error(transparent)]
    Collation(#[from] CollationError),
    #[error(transparent)]
    Path(#[from] PathError),
}
