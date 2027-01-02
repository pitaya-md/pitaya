use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use settings::write_app_file;
use vault::{Error, OutsideFile, Revision, Saved, Vault, VaultPath};

/// The texts that a vault could not take, because its folder is gone or cannot be written. They stay
/// with the data of the app until the vault is open again.
#[derive(Clone, Debug)]
pub(crate) struct HeldTexts {
    folder: PathBuf,
}

#[derive(Clone, Debug)]
pub(crate) struct HeldId(PathBuf);

#[derive(Serialize, Deserialize)]
struct HeldText {
    path: VaultPath,
    /// What the note held when the text was made from it. `None` when the text may not replace it.
    base: Option<String>,
    text: String,
}

impl HeldTexts {
    /// `None` when the id of the vault cannot name a folder.
    pub fn new(folder: &Path, vault_id: &str) -> Option<Self> {
        let is_name = |id: &str| {
            let mut bytes = id.bytes();
            !id.is_empty() && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        };
        is_name(vault_id).then(|| Self {
            folder: folder.join(vault_id),
        })
    }

    /// The texts of a file that is in no vault.
    pub fn of_file(folder: &Path, file: &OutsideFile) -> Self {
        let location = file.location().as_os_str().as_encoded_bytes();
        Self {
            folder: folder.join(format!("file-{}", Revision::of(location))),
        }
    }

    /// `base` is what the text may replace in the note.
    pub fn keep(
        &self,
        path: &VaultPath,
        previous: Option<&HeldId>,
        base: Option<Revision>,
        text: String,
    ) -> Result<HeldId, Error> {
        let text = HeldText {
            path: path.clone(),
            base: base.map(|base| base.to_string()),
            text,
        };
        self.write(previous, &text).map_err(|source| Error::Io {
            location: self.folder.clone(),
            source,
        })
    }

    /// Keeps a text until [`Self::discard_written`], while its file is being written.
    pub fn keep_while_writing(
        &self,
        path: &VaultPath,
        base: Revision,
        text: String,
    ) -> Result<(), Error> {
        self.keep(path, Some(&self.being_written()), Some(base), text)?;
        Ok(())
    }

    pub fn discard_written(&self) -> Result<(), Error> {
        self.being_written().discard()
    }

    fn being_written(&self) -> HeldId {
        HeldId(self.folder.join("being-written.json"))
    }

    fn write(&self, previous: Option<&HeldId>, held: &HeldText) -> io::Result<HeldId> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let id = previous.cloned().unwrap_or_else(|| {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            HeldId(self.folder.join(format!("{time}-{number}.json")))
        });
        write_app_file(&id.0, &serde_json::to_vec(held)?)?;
        Ok(id)
    }

    /// Puts every text into its note, or beside it as a draft when the note has changed since.
    pub fn give_back(&self, vault: &Vault) {
        self.take_each(|held| {
            let HeldText { path, base, text } = held;
            let note = vault.read(&path).ok();
            let base = note.filter(|note| Some(note.revision.to_string()) == base);
            let is_saved =
                base.is_some_and(|note| vault.save_typing(&path, note.revision, &text).is_ok());
            if !is_saved {
                vault.keep_draft(&path, None, &text)?;
            }
            Ok(())
        });
    }

    /// Puts every text into its file, or into a new one next to it when the file has changed since.
    /// Returns the new ones.
    pub fn give_back_to_file(&self, file: &OutsideFile) -> Vec<Saved> {
        let mut copies = Vec::new();
        let mut copied = None;
        self.take_each(|held| {
            let HeldText { base, text, .. } = held;
            let found = match file.read() {
                Ok(found) => Some(found),
                // A write that broke off can end in the middle of a character.
                Err(Error::NotUtf8(_)) => None,
                Err(error) => return Err(error),
            };
            let is_there = found.is_some_and(|found| {
                let is_base = Some(found.revision.to_string()) == base;
                // The held text goes away only after this.
                *found.text == *text
                    || is_base && file.save(found.revision, &text, || Ok(())).is_ok()
            });
            if !is_there && copied.as_ref() != Some(&text) {
                copies.push(file.create_copy(&text)?);
                copied = Some(text);
            }
            Ok(())
        });
        copies
    }

    /// A text stays when `take` fails.
    fn take_each(&self, mut take: impl FnMut(HeldText) -> Result<(), Error>) {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::error!("could not read {}: {error}", self.folder.display());
                }
                return;
            }
        };
        let files = entries.flatten().map(|entry| entry.path());
        let is_whole = |file: &PathBuf| file.extension().is_some_and(|kind| kind == "json");
        let mut files: Vec<_> = files.filter(is_whole).collect();
        files.sort_unstable();
        for file in files {
            let taken = read_held(&file).and_then(|held| {
                take(held)?;
                Ok(fs::remove_file(&file)?)
            });
            if let Err(error) = taken {
                log::error!("{} did not go back: {error:#}", file.display());
            }
        }
        fs::remove_dir(&self.folder).ok();
    }
}

fn read_held(file: &Path) -> anyhow::Result<HeldText> {
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}

impl HeldId {
    pub fn discard(&self) -> Result<(), Error> {
        match fs::remove_file(&self.0) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => Err(Error::Io {
                location: self.0.clone(),
                source,
            }),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_write_that_the_app_did_not_survive_leaves_the_text_in_a_copy() {
        let folder = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let location = folder.path().join("note.md");
        fs::write(&location, "one").unwrap();
        let file = OutsideFile::open(&location).unwrap();
        let held = HeldTexts::of_file(data.path(), &file);
        let (name, base) = (file.name(), file.read().unwrap().revision);
        let text = "one and ação";
        held.keep_while_writing(name, base, text.into()).unwrap();
        held.keep(name, None, Some(base), text.into()).unwrap();
        // It ends inside of a character.
        fs::write(&location, &text.as_bytes()[..10]).unwrap();

        let copies = held.give_back_to_file(&file);
        assert_eq!(copies.len(), 1);
        let copy = folder.path().join("note 2.md");
        assert_eq!(fs::read_to_string(copy).unwrap(), text);
        assert!(held.give_back_to_file(&file).is_empty());
    }
}
