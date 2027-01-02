use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use async_channel::Receiver;
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::{
    Error, FileStamp, Note, Result, Revision, Saved, decode, encode_like, first_free, lookup,
    path::{VaultPath, nfc},
    staging::{Replaced, Staged},
};

/// A text file that is in no vault. It stays where it is, and nothing but the file itself is written
/// into its folder.
#[derive(Clone, Debug)]
pub struct OutsideFile {
    /// Without symbolic links, so that saving keeps them.
    location: PathBuf,
    /// Only to name the file. It leads to nothing in a vault.
    name: VaultPath,
    is_writable: bool,
}

/// Tells about changes of an [`OutsideFile`] until it is dropped.
pub struct OutsideWatcher(#[expect(dead_code, reason = "keeps the watcher")] RecommendedWatcher);

impl OutsideFile {
    /// Blocks, as everything here does that touches the file.
    pub fn open(path: &Path) -> Result<Self> {
        let failed = |error| Error::io(path, error);
        let location = dunce::canonicalize(path).map_err(failed)?;
        let name = name_of(&location).ok_or_else(|| failed(io::ErrorKind::InvalidInput.into()))?;
        let metadata = fs::metadata(&location).map_err(failed)?;
        if metadata.is_dir() {
            return Err(Error::IsFolder(name));
        }
        if !metadata.is_file() {
            return Err(failed(io::ErrorKind::InvalidInput.into()));
        }
        Ok(Self {
            is_writable: is_writable(&location),
            location,
            name,
        })
    }

    pub fn location(&self) -> &Path {
        &self.location
    }

    pub fn name(&self) -> &VaultPath {
        &self.name
    }

    /// Whether the person could change the file when it was opened.
    pub fn is_writable(&self) -> bool {
        self.is_writable
    }

    pub fn read(&self) -> Result<Note> {
        let read = || {
            let bytes = lookup::read(&self.location)?;
            Ok((bytes, FileStamp::new(&fs::metadata(&self.location)?)))
        };
        let (bytes, stamp) = read().map_err(|error| self.error(error))?;
        let revision = Revision::of(&bytes);
        let text = decode(bytes).map_err(|_| Error::NotUtf8(self.name.clone()))?;
        Ok(Note {
            path: self.name.clone(),
            text,
            revision,
            stamp,
        })
    }

    /// Saves new text for a file that was read at `base`. Fails with [`Error::Conflict`], without
    /// writing, when the file has changed since.
    pub fn save(&self, base: Revision, text: &str) -> Result<Saved> {
        let current = lookup::read(&self.location).map_err(|error| self.error(error))?;
        let found = Revision::of(&current);
        if found != base {
            return Err(self.conflict(base, found));
        }
        let content = encode_like(&current, text);
        if *content != *current {
            let replaced = self.replace(base, &content);
            if let Replaced::Superseded(found) = replaced.map_err(|error| self.error(error))? {
                return Err(self.conflict(base, found));
            }
        }
        Ok(Saved {
            path: self.name.clone(),
            revision: Revision::of(&content),
        })
    }

    /// Writes the file again after it was deleted.
    pub fn create(&self, text: &str) -> Result<Saved> {
        let write = || {
            let mut file = File::create_new(&self.location)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()
        };
        write().map_err(|error| self.error(error))?;
        Ok(Saved {
            path: self.name.clone(),
            revision: Revision::of(text.as_bytes()),
        })
    }

    /// Writes the text into a new file next to this one, with a number in its name.
    pub fn create_copy(&self, text: &str) -> Result<Saved> {
        first_free(&self.name, |name| self.beside(name).create(text))
    }

    /// Another file in the same folder.
    pub fn beside(&self, name: &VaultPath) -> Self {
        Self {
            location: self.location.with_file_name(name.name()),
            name: name.clone(),
            is_writable: true,
        }
    }

    /// Reports when the file may have changed, also by this process. Several changes can come as one.
    pub fn watch(&self) -> Result<(OutsideWatcher, Receiver<()>)> {
        let (sender, changes) = async_channel::bounded(1);
        let name = self.name.clone();
        let is_ours = move |path: &PathBuf| name_of(path).as_ref() == Some(&name);
        let report = move |event: notify::Result<notify::Event>| {
            let is_change = event.map_or(true, |event| {
                event.need_rescan() || event.paths.iter().any(&is_ours)
            });
            if is_change {
                // A report that still waits stands for this one too.
                sender.try_send(()).ok();
            }
        };
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(report, config)?;
        // The folder, because many programs replace a file to save it.
        let folder = self.location.parent().unwrap_or(&self.location);
        watcher.watch(folder, RecursiveMode::NonRecursive)?;
        Ok((OutsideWatcher(watcher), changes))
    }

    fn replace(&self, base: Revision, content: &[u8]) -> io::Result<Replaced> {
        match self.swap(base, content) {
            Ok(Some(replaced)) => return Ok(replaced),
            // The folder may take no new file while the file itself can change.
            Err(error) if error.kind() != io::ErrorKind::PermissionDenied => return Err(error),
            Ok(None) | Err(_) => {}
        }
        let found = Revision::of(&lookup::read(&self.location)?);
        if found != base {
            return Ok(Replaced::Superseded(found));
        }
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&self.location)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(Replaced::Done)
    }

    /// Nothing when a new file could not stand for this one, because it would lose its owner, its
    /// other names or what the system knows about it.
    fn swap(&self, base: Revision, content: &[u8]) -> io::Result<Option<Replaced>> {
        let original = lookup::metadata(&self.location)?;
        if has_other_names(&original) {
            return Ok(None);
        }
        let staged = Staged::beside(&self.location, content)?;
        let copy = lookup::metadata(staged.location())?;
        let is_alike = has_same_owner(&original, &copy)
            && attributes(&self.location)? == attributes(staged.location())?;
        if !is_alike {
            return Ok(None);
        }
        staged.swap(&self.location, base).map(Some)
    }

    fn conflict(&self, expected: Revision, current: Revision) -> Error {
        Error::Conflict {
            path: self.name.clone(),
            expected,
            current,
        }
    }

    fn error(&self, error: io::Error) -> Error {
        Error::at(&self.name, &self.location, error)
    }
}

/// On some systems the name of a file can hold what separates folders here, or be no text.
fn name_of(location: &Path) -> Option<VaultPath> {
    let name = location.file_name()?.to_string_lossy();
    VaultPath::parse(&nfc(&name).replace('\\', "_")).ok()
}

fn is_writable(location: &Path) -> bool {
    let opened = OpenOptions::new().write(true).open(location);
    opened.map_or_else(
        |error| {
            !matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            )
        },
        |_| true,
    )
}

#[cfg(unix)]
fn has_other_names(metadata: &Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(metadata) > 1
}

#[cfg(not(unix))]
fn has_other_names(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn has_same_owner(left: &Metadata, right: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    (left.uid(), left.gid()) == (right.uid(), right.gid())
}

#[cfg(not(unix))]
fn has_same_owner(_: &Metadata, _: &Metadata) -> bool {
    true
}

/// The names of the extended attributes, which copying a file on Linux leaves behind. They also hold
/// its access list.
#[cfg(target_os = "linux")]
fn attributes(location: &Path) -> io::Result<Vec<u8>> {
    use rustix::io::Errno;

    let mut names = vec![0; 64 * 1024];
    match rustix::fs::listxattr(location, &mut names[..]) {
        Ok(length) => names.truncate(length),
        Err(Errno::NOTSUP) => names.clear(),
        Err(error) => return Err(error.into()),
    }
    Ok(names)
}

#[cfg(not(target_os = "linux"))]
fn attributes(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn a_save_never_replaces_what_another_program_wrote() {
        let folder = tempfile::tempdir().unwrap();
        let location = folder.path().join("note.md");
        fs::write(&location, "one\r\n").unwrap();
        let file = OutsideFile::open(&location).unwrap();
        let first = file.read().unwrap().revision;
        let second = file.save(first, "two\n").unwrap().revision;
        assert_eq!(fs::read_to_string(&location).unwrap(), "two\r\n");

        fs::write(&location, "theirs").unwrap();
        let refused = file.save(second, "three\n").unwrap_err();
        assert!(matches!(refused, Error::Conflict { .. }));
        assert_eq!(fs::read_to_string(&location).unwrap(), "theirs");
        assert_eq!(file.create_copy("mine").unwrap().path.as_str(), "note 2.md");
        assert_eq!(names(folder.path()), ["note 2.md", "note.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_links_and_permissions() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

        let folder = tempfile::tempdir().unwrap();
        let path = |name| folder.path().join(name);
        fs::write(path("real.md"), "one").unwrap();
        fs::set_permissions(path("real.md"), fs::Permissions::from_mode(0o640)).unwrap();
        symlink("real.md", path("link.md")).unwrap();
        let file = OutsideFile::open(&path("link.md")).unwrap();
        let one = file.read().unwrap().revision;
        let two = file.save(one, "two").unwrap().revision;
        assert!(path("link.md").is_symlink());
        assert_eq!(fs::read_to_string(path("real.md")).unwrap(), "two");
        let mode = fs::metadata(path("real.md")).unwrap().mode();
        assert_eq!(mode & 0o777, 0o640);

        fs::hard_link(path("real.md"), path("other.md")).unwrap();
        file.save(two, "three").unwrap();
        assert_eq!(fs::read_to_string(path("other.md")).unwrap(), "three");
        assert_eq!(names(folder.path()), ["link.md", "other.md", "real.md"]);
    }
}
