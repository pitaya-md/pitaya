use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use vault::{Error, RecoveredId, Revision, Vault, VaultPath};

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

    fn keep(&self, previous: Option<&HeldId>, held: &HeldText) -> io::Result<HeldId> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        fs::create_dir_all(&self.folder)?;
        let id = previous.cloned().unwrap_or_else(|| {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            HeldId(self.folder.join(format!("{time}-{number}.json")))
        });
        let staged = id.0.with_extension("new");
        fs::write(&staged, serde_json::to_vec(held)?)?;
        fs::rename(staged, &id.0)?;
        Ok(id)
    }

    /// Puts every text into its note, or beside it as a draft when the note has changed since.
    pub fn give_back(&self, vault: &Vault) {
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
            if let Err(error) = give_back(&file, vault) {
                log::error!("{} did not go back: {error:#}", file.display());
            }
        }
        fs::remove_dir(&self.folder).ok();
    }
}

fn give_back(file: &Path, vault: &Vault) -> anyhow::Result<()> {
    let HeldText { path, base, text } = serde_json::from_slice(&fs::read(file)?)?;
    let note = vault.read(&path).ok();
    let base = note.filter(|note| Some(note.revision.to_string()) == base);
    let is_saved = base.is_some_and(|note| vault.save_typing(&path, note.revision, &text).is_ok());
    if !is_saved {
        vault.keep_draft(&path, None, &text)?;
    }
    fs::remove_file(file)?;
    Ok(())
}

/// Keeps the text of notes that cannot be saved: in the vault, or outside of it when that takes none.
#[derive(Clone)]
pub(crate) struct Drafts {
    vault: Vault,
    held: Option<HeldTexts>,
}

#[derive(Clone, Debug)]
pub(crate) enum DraftId {
    Recovered(RecoveredId),
    Held(HeldId),
}

impl Drafts {
    pub fn new(vault: Vault, held: Option<HeldTexts>) -> Self {
        Self { vault, held }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// `base` is what the text may replace in the note.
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
        let refused = match self.vault.keep_draft(path, recovered, &text) {
            Err(error) => error,
            Ok(kept) => {
                if let Some(held) = held {
                    discard_held(held)?;
                }
                return Ok(DraftId::Recovered(kept));
            }
        };
        let texts = self.held.as_ref().ok_or(refused)?;
        let text = HeldText {
            path: path.clone(),
            base: base.map(|base| base.to_string()),
            text,
        };
        let kept = texts.keep(held, &text);
        kept.map(DraftId::Held).map_err(|source| Error::Io {
            location: texts.folder.clone(),
            source,
        })
    }

    pub fn discard(&self, id: &DraftId) -> Result<(), Error> {
        match id {
            DraftId::Recovered(id) => self.vault.discard_recovered(id),
            DraftId::Held(id) => discard_held(id),
        }
    }
}

fn discard_held(HeldId(file): &HeldId) -> Result<(), Error> {
    match fs::remove_file(file) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(Error::Io {
            location: file.clone(),
            source,
        }),
        _ => Ok(()),
    }
}
