use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::SetupError;

/// A change of one settings file. Only these lines are shown, because the rest of the file can hold
/// the secrets of other servers.
#[derive(Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub path: PathBuf,
    pub removed: String,
    pub added: String,
    pub(crate) before: Option<String>,
    pub(crate) after: String,
}

impl std::fmt::Debug for FileEdit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FileEdit")
            .field("path", &self.path)
            .field("removed", &self.removed)
            .field("added", &self.added)
            .finish_non_exhaustive()
    }
}

/// The text of a settings file, or nothing when there is none.
pub(crate) fn read(path: &Path) -> Result<Option<String>, SetupError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            Err(SetupError::Unreadable(path.to_owned()))
        }
        Err(error) => Err(failed(path, error)),
    }
}

fn failed(path: &Path, error: io::Error) -> SetupError {
    SetupError::Io {
        path: path.to_owned(),
        error,
    }
}

impl FileEdit {
    pub(crate) fn apply(&self) -> Result<(), SetupError> {
        let failed = |error| failed(&self.path, error);
        let folder = self.path.parent().unwrap_or(Path::new("."));
        if self.before.is_none() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        // The settings of many people are links into a folder of their own.
        let target = match self.before {
            Some(_) => self.path.canonicalize().map_err(failed)?,
            None => self.path.clone(),
        };
        let mut file = NamedTempFile::new_in(target.parent().unwrap_or(folder)).map_err(failed)?;
        file.write_all(self.after.as_bytes()).map_err(failed)?;
        file.as_file().sync_all().map_err(failed)?;
        if self.before.is_some() {
            let permissions = target.metadata().map_err(failed)?.permissions();
            file.as_file()
                .set_permissions(permissions)
                .map_err(failed)?;
        }
        if read(&self.path)? != self.before {
            return Err(SetupError::Changed(self.path.clone()));
        }
        let written = match self.before {
            Some(_) => file.persist(&target),
            None => file.persist_noclobber(&target),
        };
        written.map(drop).map_err(|error| failed(error.error))
    }
}
