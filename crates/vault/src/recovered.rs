use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    Error, Result, Saved, Vault, create_config_folder, first_free,
    path::VaultPath,
    staging::{Staging, rename_exclusive},
};

/// Text that could not go into its note: what a crash left behind, and drafts of notes that cannot
/// be saved at the moment.
pub(crate) struct Recovered {
    folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecoveredId(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredItem {
    pub id: RecoveredId,
    pub saved: SystemTime,
    /// The file name of the note, or `None` for what a crash left behind.
    pub name: Option<String>,
}

impl Recovered {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn keep(&self, location: &Path, name: &str) -> io::Result<RecoveredId> {
        create_config_folder(&self.folder)?;
        let mut time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        loop {
            let id = RecoveredId(format!("{time}-{name}"));
            match rename_exclusive(location, &self.location(&id)) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => time += 1,
                kept => return kept.map(|()| id),
            }
        }
    }

    fn write(
        &self,
        staging: &Staging,
        name: &str,
        previous: Option<&RecoveredId>,
        bytes: &[u8],
    ) -> io::Result<RecoveredId> {
        let staged = staging.new_file(bytes)?;
        if let Some(previous) = previous {
            create_config_folder(&self.folder)?;
            staged.overwrite(&self.location(previous))?;
            return Ok(previous.clone());
        }
        let id = self.keep(staged.location(), name)?;
        Ok(id)
    }

    fn location(&self, id: &RecoveredId) -> PathBuf {
        self.folder.join(&id.0)
    }

    fn items(&self) -> io::Result<Vec<RecoveredItem>> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut items = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && let Ok(name) = entry.file_name().into_string()
                && let Some(item) = RecoveredItem::parse(name)
            {
                items.push(item);
            }
        }
        items.sort_unstable_by_key(|item| Reverse(item.saved));
        Ok(items)
    }
}

impl RecoveredItem {
    fn parse(file_name: String) -> Option<Self> {
        let (time, name) = file_name.split_once('-')?;
        let saved = UNIX_EPOCH.checked_add(Duration::from_millis(time.parse().ok()?))?;
        let name = (!Staging::is_staged_name(name)).then(|| name.to_owned());
        Some(Self {
            id: RecoveredId(file_name),
            saved,
            name,
        })
    }
}

impl Vault {
    /// The texts in `.pitaya/recovered`, the latest first.
    pub fn recovered(&self) -> Result<Vec<RecoveredItem>> {
        let recovered = &self.inner.recovered;
        recovered
            .items()
            .map_err(|error| Error::io(recovered.folder(), error))
    }

    pub fn read_recovered(&self, id: &RecoveredId) -> Result<Vec<u8>> {
        let location = self.inner.recovered.location(id);
        fs::read(&location).map_err(|error| Error::io(&location, error))
    }

    /// Keeps the text of a note that cannot be saved. Give the id back to replace that draft with
    /// a newer one.
    pub fn keep_draft(
        &self,
        note: &VaultPath,
        previous: Option<&RecoveredId>,
        text: impl AsRef<[u8]>,
    ) -> Result<RecoveredId> {
        self.inner.check_root()?;
        let recovered = &self.inner.recovered;
        recovered
            .write(&self.inner.staging, note.name(), previous, text.as_ref())
            .map_err(|error| Error::io(recovered.folder(), error))
    }

    /// Moves a recovered text into a new note at `path`, or next to it when that is taken.
    pub fn restore_recovered(&self, id: &RecoveredId, path: &VaultPath) -> Result<Saved> {
        let bytes = self.read_recovered(id)?;
        let saved = first_free(path, |candidate| self.create(candidate, &bytes))?;
        self.discard_recovered(id)?;
        Ok(saved)
    }

    pub fn discard_recovered(&self, id: &RecoveredId) -> Result<()> {
        let location = self.inner.recovered.location(id);
        match fs::remove_file(&location) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(Error::io(&location, error))
            }
            _ => Ok(()),
        }
    }
}
