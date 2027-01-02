use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use notes_index::Bookmarks;
use parking_lot::Mutex;
use serde::Serialize;
use vault::{
    Entry, Error, FileStamp, NoteVersion, Revision, Saved, Vault, VaultPath, VersionReason,
};

use crate::{
    CoreError,
    vault_notes::NotesIndex,
    vault_plugins::PluginsSlot,
    vault_search::SearchIndex,
    vault_sync::{self, SyncState},
};

/// How often a write starts again because something else wrote the file meanwhile.
const ATTEMPTS: usize = 8;

/// A vault in a folder of this phone. Paths are relative to it.
///
/// It does not follow what other programs write, because on iOS that takes an open file for every
/// note. [`OpenVault::entries`] looks at the disk again.
#[derive(uniffi::Object)]
pub struct OpenVault {
    pub(crate) vault: Vault,
    pub(crate) sync: Arc<SyncState>,
    pub(crate) search: Mutex<SearchIndex>,
    pub(crate) notes: Mutex<NotesIndex>,
    pub(crate) plugins: Arc<PluginsSlot>,
    /// The notes that a person types in, with what the last of these writes put on the disk.
    typed: Mutex<HashMap<VaultPath, Revision>>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VaultIdentity {
    pub id: String,
    /// `None` when the vault is called like its folder.
    pub name: Option<String>,
}

/// A file or folder. Times are in milliseconds since 1970, as JavaScript counts.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub path: String,
    /// The path as the disk spells it, when that is not `path`. Only [`OpenVault::entries`] tells.
    pub disk_path: Option<String>,
    pub is_folder: bool,
    pub size: f64,
    pub modified: f64,
    pub created: f64,
}

/// `revision` is the BLAKE3 hash of the bytes on the disk.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TextFile {
    pub text: String,
    pub revision: String,
    pub size: f64,
    pub modified: f64,
    pub created: f64,
}

/// Why a note got another text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ChangeReason {
    Edit,
    External,
    Restore,
}

/// A text that a note had until `saved`, in milliseconds since 1970.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeptVersion {
    pub id: String,
    pub saved: f64,
    pub reason: ChangeReason,
    pub size: f64,
    /// The start of its revision.
    pub hash: String,
}

#[uniffi::export]
impl OpenVault {
    /// Makes the folder a vault when it is not one yet. It can be open only once at a time.
    #[uniffi::constructor]
    pub fn new(location: &str) -> Result<Self, CoreError> {
        let (vault, events) = Vault::open_unwatched(location)?;
        let sync = Arc::<SyncState>::default();
        let plugins = Arc::<PluginsSlot>::default();
        vault_sync::follow_vault(events, &sync, &plugins)?;
        Ok(Self {
            vault,
            sync,
            search: Mutex::default(),
            notes: Mutex::default(),
            plugins,
            typed: Mutex::default(),
        })
    }

    /// Whether the folder that was opened is still where it was.
    pub fn is_present(&self) -> bool {
        self.vault.is_present()
    }

    pub fn identity(&self) -> Result<VaultIdentity, CoreError> {
        let info = self.vault.info()?;
        Ok(VaultIdentity {
            id: info.id,
            name: info.name,
        })
    }

    pub fn set_name(&self, name: Option<String>) -> Result<(), CoreError> {
        Ok(self.vault.set_name(name.as_deref())?)
    }

    /// Every file and folder that the app shows, each folder before what is in it.
    pub fn entries(&self) -> Result<Vec<VaultEntry>, CoreError> {
        self.vault.rescan()?;
        let snapshot = self.vault.snapshot();
        let with_disk_path = |entry: &Entry| {
            let path = entry.path();
            let disk_path = snapshot.disk_path(path);
            VaultEntry {
                disk_path: (disk_path != Path::new(path.as_str()))
                    .then(|| disk_path.to_string_lossy().into_owned()),
                ..VaultEntry::from(entry)
            }
        };
        Ok(snapshot.entries().map(with_disk_path).collect())
    }

    /// What is directly in a folder, hidden or not.
    pub fn list(&self, folder: &str) -> Result<Vec<VaultEntry>, CoreError> {
        let entries = self.vault.list(&parse(folder)?)?;
        Ok(entries.iter().map(VaultEntry::from).collect())
    }

    pub fn stat(&self, path: &str) -> Result<VaultEntry, CoreError> {
        Ok(VaultEntry::from(&self.vault.stat(&parse(path)?)?))
    }

    pub fn read_text(&self, path: &str) -> Result<TextFile, CoreError> {
        let note = self.vault.read(&parse(path)?)?;
        Ok(TextFile::new(
            note.text.to_string(),
            note.revision,
            &note.stamp,
        ))
    }

    /// The same for many files. A file that cannot be read is `None`.
    pub fn read_texts(&self, paths: Vec<String>) -> Vec<Option<TextFile>> {
        paths.iter().map(|path| self.read_text(path).ok()).collect()
    }

    pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>, CoreError> {
        Ok(self.vault.read_bytes(&parse(path)?)?.bytes)
    }

    /// Writes a text whatever the file had. A note keeps its line endings, and its history the text
    /// that it had. When a person `is_typing`, it keeps only some of the texts typed here, but always
    /// one that came from elsewhere. Creates the file, and the folders on the way to it.
    pub fn write_text(
        &self,
        path: &str,
        text: &str,
        is_typing: bool,
    ) -> Result<TextFile, CoreError> {
        let path = parse(path)?;
        let typed = self.typed.lock().get(&path).copied();
        let revision = self.write(&path, text.as_bytes(), |base| {
            if is_typing && typed == Some(base) {
                self.vault.save_typing(&path, base, text)
            } else {
                self.vault.edit(&path, base, text)
            }
        })?;
        if is_typing {
            self.typed.lock().insert(path.clone(), revision);
        }
        let entry = self.vault.stat(&path)?;
        let stamp = entry.stamp().ok_or(Error::IsFolder(path))?;
        Ok(TextFile::new(text.to_owned(), revision, stamp))
    }

    /// Writes a text made from `base`. Returns whether the file still had that text, and writes
    /// nothing when it did not. Creates a file that is missing when `base` is empty.
    pub fn edit_text(&self, path: &str, base: &str, text: &str) -> Result<bool, CoreError> {
        let path = parse(path)?;
        let saved = match self.vault.read(&path) {
            Ok(note) if note.text.as_ref() == base => self.vault.edit(&path, note.revision, text),
            Ok(_) => return Ok(false),
            Err(Error::NotFound(_)) if base.is_empty() => self.vault.create(&path, text.as_bytes()),
            Err(error) => return Err(error.into()),
        };
        match saved {
            Err(Error::Conflict { .. } | Error::AlreadyExists(_)) => Ok(false),
            saved => Ok(saved.map(|_| true)?),
        }
    }

    pub fn write_bytes(&self, path: &str, bytes: Vec<u8>) -> Result<(), CoreError> {
        let path = parse(path)?;
        self.write(&path, &bytes, |base| {
            self.vault.replace(&path, base, &bytes)
        })?;
        Ok(())
    }

    /// Does nothing when the folder exists.
    pub fn create_folder(&self, path: &str) -> Result<(), CoreError> {
        let path = parse(path)?;
        if self.vault.stat(&path).is_ok_and(|entry| entry.is_folder()) {
            return Ok(());
        }
        Ok(self.vault.create_folder(&path)?)
    }

    /// Never replaces what is at `to`. Returns the new path as the vault stores it. Comments and
    /// bookmarks go along.
    pub fn rename(&self, from: &str, to: &str) -> Result<String, CoreError> {
        let from = parse(from)?;
        let path = self.vault.rename(&from, &parse(to)?)?;
        if !from.is_config() {
            if let Err(error) = comments::relocate(&self.vault, &from, &path) {
                log::error!("the comments of {from} did not move with it: {error}");
            }
            if let Err(error) = Bookmarks::rename(&self.vault, &from, &path) {
                log::error!("the bookmark of {from} did not move with it: {error}");
            }
        }
        Ok(path.as_str().to_owned())
    }

    /// Moves a file or folder to the trash of the vault. What the app keeps in `.pitaya` goes for
    /// good.
    pub fn delete(&self, path: &str) -> Result<(), CoreError> {
        let path = parse(path)?;
        let id = self.vault.delete(&path)?;
        if path.is_config() {
            self.vault.delete_trashed(&id)?;
        } else if let Err(error) = Bookmarks::remove_within(&self.vault, &path) {
            log::error!("the bookmark of {path} did not go with it: {error}");
        }
        Ok(())
    }

    /// The earlier texts of a note, the latest first.
    pub fn versions(&self, note: &str) -> Result<Vec<KeptVersion>, CoreError> {
        let versions = self.vault.versions(&parse(note)?)?;
        Ok(versions.iter().map(KeptVersion::from).collect())
    }

    pub fn read_version(&self, note: &str, id: &str) -> Result<String, CoreError> {
        let note = parse(note)?;
        let versions = self.vault.versions(&note)?;
        let version = versions.iter().find(|version| version.id.as_str() == id);
        let version = version.ok_or_else(|| Error::NotFound(note.clone()))?;
        Ok(self.vault.read_version(&note, &version.id)?)
    }

    /// Keeps a text that the note does not have any more, or will not have in a moment. A write
    /// already does this for the text on the disk.
    pub fn keep_version(
        &self,
        note: &str,
        text: &str,
        reason: ChangeReason,
    ) -> Result<(), CoreError> {
        Ok(self
            .vault
            .keep_version(&parse(note)?, text, reason.into())?)
    }
}

impl OpenVault {
    pub(crate) fn vault(&self) -> &Vault {
        &self.vault
    }

    fn write(
        &self,
        path: &VaultPath,
        bytes: &[u8],
        replace: impl Fn(Revision) -> vault::Result<Saved>,
    ) -> vault::Result<Revision> {
        let mut attempts = 1;
        loop {
            let saved = match self.vault.read_bytes(path) {
                Ok(current) => replace(current.revision),
                Err(Error::NotFound(_)) => self.vault.create(path, bytes),
                Err(error) => return Err(error),
            };
            match saved {
                Err(Error::Conflict { .. } | Error::AlreadyExists(_) | Error::NotFound(_))
                    if attempts < ATTEMPTS =>
                {
                    attempts += 1;
                }
                saved => return Ok(saved?.revision),
            }
        }
    }
}

pub(crate) fn parse(path: &str) -> Result<VaultPath, CoreError> {
    Ok(VaultPath::parse(path)?)
}

/// Nothing is the folder of the vault itself.
pub(crate) fn parse_folder(path: &str) -> Result<VaultPath, CoreError> {
    if path.is_empty() {
        return Ok(VaultPath::root());
    }
    parse(path)
}

pub(crate) fn milliseconds(time: SystemTime) -> f64 {
    let since_1970 = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since_1970.as_secs_f64() * 1000.
}

fn times(stamp: &FileStamp) -> (f64, f64) {
    let created = stamp.made().unwrap_or(stamp.modified);
    (milliseconds(stamp.modified), milliseconds(created))
}

impl TextFile {
    fn new(text: String, revision: Revision, stamp: &FileStamp) -> Self {
        let (modified, created) = times(stamp);
        Self {
            text,
            revision: revision.to_string(),
            size: stamp.size as f64,
            modified,
            created,
        }
    }
}

impl From<&Entry> for VaultEntry {
    fn from(entry: &Entry) -> Self {
        let (modified, created) = entry.stamp().map_or((0., 0.), times);
        Self {
            path: entry.path().as_str().to_owned(),
            disk_path: None,
            is_folder: entry.is_folder(),
            size: entry.stamp().map_or(0., |stamp| stamp.size as f64),
            modified,
            created,
        }
    }
}

impl From<ChangeReason> for VersionReason {
    fn from(reason: ChangeReason) -> Self {
        match reason {
            ChangeReason::Edit => Self::Edit,
            ChangeReason::External => Self::External,
            ChangeReason::Restore => Self::Restore,
        }
    }
}

impl From<&NoteVersion> for KeptVersion {
    fn from(version: &NoteVersion) -> Self {
        Self {
            id: version.id.as_str().to_owned(),
            saved: milliseconds(version.saved),
            reason: match version.reason {
                VersionReason::Edit => ChangeReason::Edit,
                VersionReason::External => ChangeReason::External,
                VersionReason::Restore => ChangeReason::Restore,
            },
            size: version.size as f64,
            hash: version.hash.as_str().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn keeps_what_a_write_and_a_deletion_replace() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let vault = OpenVault::new(root.to_str().unwrap()).unwrap();
        vault.write_text("Plans/Trip.md", "first", false).unwrap();
        std::fs::write(root.join("Plans/Trip.md"), "one\r\ntwo\r\n").unwrap();

        let saved = vault
            .write_text("Plans/Trip.md", "one\nthree\n", false)
            .unwrap();
        let bytes = std::fs::read(root.join("Plans/Trip.md")).unwrap();
        assert_eq!(bytes, b"one\r\nthree\r\n");
        assert_eq!(saved.revision, Revision::of(&bytes).to_string());
        assert_eq!(
            saved.revision,
            vault.read_text("Plans/Trip.md").unwrap().revision
        );
        let versions = vault.versions("Plans/Trip.md").unwrap();
        let kept = vault.read_version("Plans/Trip.md", &versions[0].id);
        assert_eq!(kept.unwrap(), "one\r\ntwo\r\n");

        std::fs::write(root.join("Plans/Other.md"), "from another app").unwrap();
        let paths = |vault: &OpenVault| -> Vec<_> {
            let entries = vault.entries().unwrap();
            entries.into_iter().map(|entry| entry.path).collect()
        };
        assert_eq!(paths(&vault), ["Plans", "Plans/Other.md", "Plans/Trip.md"]);
        assert!(vault.rename("Plans/Trip.md", "Plans/Other.md").is_err());

        vault.delete("Plans").unwrap();
        vault
            .write_text(".pitaya/themes/x/theme.css", "x", false)
            .unwrap();
        vault.delete(".pitaya/themes/x").unwrap();
        assert_eq!(paths(&vault), [""; 0]);
        let trash = vault.vault.trash().unwrap();
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].path.as_str(), "Plans");
    }

    #[test]
    fn an_edit_writes_only_over_the_text_that_it_read() {
        let folder = tempfile::tempdir().unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let on_disk = folder.path().join("Note.md");
        assert!(vault.edit_text("Note.md", "", "one\n").unwrap());
        std::fs::write(&on_disk, "from a sync\r\n").unwrap();
        assert!(!vault.edit_text("Note.md", "one\n", "two\n").unwrap());
        assert!(!vault.edit_text("Note.md", "", "two\n").unwrap());
        assert_eq!(std::fs::read(&on_disk).unwrap(), b"from a sync\r\n");
        let base = vault.read_text("Note.md").unwrap().text;
        assert!(vault.edit_text("Note.md", &base, "two\n").unwrap());
        assert_eq!(std::fs::read(&on_disk).unwrap(), b"two\r\n");
        std::fs::remove_file(&on_disk).unwrap();
        assert!(vault.edit_text("Note.md", "two\n", "three\n").is_err());
        assert!(!on_disk.exists());
    }

    #[test]
    fn typing_never_loses_a_text_from_elsewhere() {
        let folder = tempfile::tempdir().unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let on_disk = folder.path().join("Note.md");
        let type_text = |text: &str| vault.write_text("Note.md", text, true).unwrap();
        std::fs::write(&on_disk, "first").unwrap();

        type_text("first a");
        type_text("first ab");
        std::fs::write(&on_disk, "from another app").unwrap();
        type_text("first abc");
        type_text("first abcd");

        let versions = vault.versions("Note.md").unwrap();
        let kept = versions.iter();
        let kept: Vec<_> = kept
            .map(|version| vault.read_version("Note.md", &version.id).unwrap())
            .collect();
        assert!(kept.contains(&"from another app".to_owned()), "{kept:?}");
        assert!(kept.contains(&"first".to_owned()), "{kept:?}");
        assert!(!kept.contains(&"first abc".to_owned()), "{kept:?}");
    }
}
