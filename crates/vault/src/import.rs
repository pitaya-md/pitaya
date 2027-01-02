use std::{fs, io, path::Path};

use crate::{
    Error, Result, Vault, cache, create_config_folder, path::VaultPath, staging::rename_exclusive,
    trash::files_in,
};

const CACHE: &str = "import";
const CONTENT: &str = "content";

impl Vault {
    /// Adds a folder with what `fill` writes into it. The folder appears complete, or not at all
    /// when `fill` fails, and never replaces what is at `path`.
    ///
    /// `fill` works in an empty folder on the same disk. What a crash leaves there goes away with
    /// the next call.
    pub fn import_folder<T, E: From<Error>>(
        &self,
        path: &VaultPath,
        fill: impl FnOnce(&Path) -> Result<T, E>,
    ) -> Result<T, E> {
        let (folder, lock) = self.cache_folder(CACHE)?;
        let failed = |error| Error::io(&folder, error);
        let _alone = cache::lock_file(&lock).map_err(failed)?;
        clear(&folder).map_err(failed)?;
        let content = folder.join(CONTENT);
        create_config_folder(&content).map_err(failed)?;
        let filled = fill(&content).and_then(|filled| {
            self.place_folder(&content, path)?;
            Ok(filled)
        });
        if let Err(error) = cache::remove(&folder, &lock) {
            log::warn!("could not remove {}: {error}", folder.display());
        }
        filled
    }

    fn place_folder(&self, content: &Path, path: &VaultPath) -> Result<()> {
        let files = files_in(content).map_err(|error| Error::io(content, error))?;
        self.check_arrivals_below(path, &files)?;
        let (claim, outermost) = self.claim_new(path, None)?;
        let located = self.inner.locate(path)?;
        self.create_parent(path)?;
        rename_exclusive(content, &located.location)
            .map_err(|error| Error::at(&located.path, &located.location, error))?;
        self.settle(claim, &[outermost]);
        Ok(())
    }
}

pub(crate) fn clear(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
