use std::io;

use crate::{
    Error, Result, TrashId, Vault, VaultPath, create_config_folder, lookup,
    staging::rename_exclusive,
    state::{Territory, config_folder},
};

/// Where the comments of a note are, and of the notes in a folder with that name. The crate
/// `comments` knows what is in them.
struct Places {
    file: VaultPath,
    folder: VaultPath,
}

impl Places {
    fn of(path: &VaultPath) -> Self {
        let comments = config_folder().child("comments");
        let above = path.parent().unwrap_or_else(VaultPath::root);
        let above = above
            .components()
            .fold(comments, |folder, name| folder.child(name));
        Self::in_folder(&above, path.name())
    }

    fn in_folder(folder: &VaultPath, name: &str) -> Self {
        Self {
            file: folder.child(&format!("{name}.json")),
            folder: folder.child(name),
        }
    }

    fn each(self) -> [VaultPath; 2] {
        [self.file, self.folder]
    }
}

impl Vault {
    /// Takes the comments of what went to the trash along, so that a new note at `path` starts
    /// without them.
    pub(crate) fn trash_comments(&self, id: &TrashId, path: &VaultPath) {
        if self.inner.territory(path) != Territory::Indexed {
            return;
        }
        let kept = Places::in_folder(&self.inner.trash.comments(id), path.name());
        for (from, to) in Places::of(path).each().iter().zip(kept.each()) {
            if let Err(error) = self.move_comments(from, &to) {
                log::warn!("the comments of {path} did not follow into the trash: {error}");
            }
        }
    }

    /// Brings them back to where the note is now. Other comments that are there without a note go to
    /// the trash.
    pub(crate) fn restore_comments(
        &self,
        id: &TrashId,
        path: &VaultPath,
        restored: &VaultPath,
    ) -> Result<()> {
        let kept = Places::in_folder(&self.inner.trash.comments(id), path.name());
        for (from, to) in kept.each().iter().zip(Places::of(restored).each()) {
            match self.move_comments(from, &to) {
                Err(Error::AlreadyExists(_)) => {
                    self.delete(&to)?;
                    self.move_comments(from, &to)?;
                }
                moved => moved?,
            }
        }
        self.inner
            .trash
            .remove_comments(id)
            .map_err(|error| Error::io(self.inner.trash.folder(), error))
    }

    /// The watcher reports both places as changed, because nobody else tells the app.
    fn move_comments(&self, from: &VaultPath, to: &VaultPath) -> Result<()> {
        let inner = &self.inner;
        let _claim = inner.locks.acquire([inner.key(from), inner.key(to)]);
        let source = inner.locate(from)?.location;
        match lookup::metadata(&source) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            found => found.map_err(|error| Error::io(&source, error))?,
        };
        let target = inner.locate(to)?.location;
        if let Some(folder) = target.parent() {
            create_config_folder(folder).map_err(|error| Error::io(folder, error))?;
        }
        rename_exclusive(&source, &target).map_err(|error| Error::at(to, &target, error))?;
        inner.forget(from);
        inner.forget(to);
        Ok(())
    }
}
