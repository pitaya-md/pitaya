use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    mem,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

use uuid::Uuid;

use crate::{
    FileTimes,
    cache::{self, FileLock, create_config_folder},
    lookup::{self, lookup, when_free},
    note::Revision,
    recovered::Recovered,
    state::WRITES_LOCK,
};

/// The folder in which new file content is completed before it appears under its real name.
///
/// The owner of the vault has one folder and all guests share another. A guest shares the lock of
/// that folder while it has a file there, so a file that nobody holds the lock for was left by a
/// crash. Only an owner clears the two folders, when it opens the vault.
///
/// A staged file is named after the revision it was created for. After a swap it holds the version
/// that was in the note, which may exist nowhere else, so a leftover is deleted only when its
/// content still matches its name.
pub(crate) struct Staging {
    folder: PathBuf,
    next: AtomicU64,
    guest: Option<Uuid>,
}

pub(crate) struct Staged {
    location: PathBuf,
    revision: Revision,
    /// Held for each swap. Without it, a process that finds a conflict would show its own version to
    /// other processes for a moment, and they could build on text that is then taken back.
    writes: PathBuf,
    /// Released after the staged file is gone, because fields drop after the value itself.
    _presence: Option<FileLock>,
}

pub(crate) enum Replaced {
    Done,
    /// The target no longer held the expected revision and was left as it was found.
    Superseded(Revision),
}

impl Staging {
    pub fn open(folder: PathBuf, recovered: &Recovered) -> io::Result<Self> {
        clear(&folder, recovered)?;
        Ok(Self {
            folder,
            next: AtomicU64::new(0),
            guest: None,
        })
    }

    /// Whether a file name is one that `stage` gives.
    pub fn is_staged_name(name: &str) -> bool {
        name.split_once('-').is_some_and(|(writer, revision)| {
            let number = match writer.split_once('.') {
                Some((guest, number)) if Uuid::try_parse(guest).is_ok() => number,
                _ => writer,
            };
            number.parse::<u64>().is_ok() && revision.parse::<blake3::Hash>().is_ok()
        })
    }

    pub fn for_guest(folder: PathBuf) -> Self {
        Self {
            folder,
            next: AtomicU64::new(0),
            guest: Some(Uuid::new_v4()),
        }
    }

    /// Removes the folder of the guests, unless one of them is writing.
    pub fn clear_guests(folder: &Path, recovered: &Recovered) -> io::Result<()> {
        let lock = cache::lock_path(folder);
        if !folder.exists() && !lock.exists() {
            return Ok(());
        }
        let Some(_alone) = cache::try_lock_file(&lock)? else {
            return Ok(());
        };
        clear(folder, recovered)?;
        cache::remove(folder, &lock)
    }

    pub fn new_file(&self, bytes: &[u8]) -> io::Result<Staged> {
        self.stage(bytes, |location| File::create_new(location))
    }

    pub fn new_version(&self, original: &Path, bytes: &[u8]) -> io::Result<Staged> {
        self.stage(bytes, |location| copy_to_fill(original, location))
    }

    fn stage(
        &self,
        bytes: &[u8],
        create: impl Fn(&Path) -> io::Result<File>,
    ) -> io::Result<Staged> {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let revision = Revision::of(bytes);
        let (name, presence) = match self.guest {
            Some(guest) => {
                let presence = cache::share_lock_file(&cache::lock_path(&self.folder))?;
                (format!("{}.{number}", guest.simple()), Some(presence))
            }
            None => (number.to_string(), None),
        };
        let staged = Staged {
            location: self.folder.join(format!("{name}-{revision}")),
            revision,
            writes: self.folder.with_file_name(WRITES_LOCK),
            _presence: presence,
        };
        create_config_folder(&self.folder)?;
        fill(create(&staged.location)?, bytes)?;
        Ok(staged)
    }
}

fn copy_to_fill(original: &Path, location: &Path) -> io::Result<File> {
    lookup(|| fs::copy(original, location))?;
    let file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(location)?;
    copy_creation_time(original, &file)?;
    Ok(file)
}

fn fill(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

impl Staged {
    /// A new version of a file that is in no vault, as a hidden file next to it. It has no lock that
    /// other processes know, so use only [`Self::swap`].
    pub fn beside(original: &Path, bytes: &[u8]) -> io::Result<Self> {
        let name = format!(".pitaya-{}", Uuid::new_v4().simple());
        let staged = Self {
            location: original.with_file_name(name),
            revision: Revision::of(bytes),
            writes: PathBuf::new(),
            _presence: None,
        };
        fill(copy_to_fill(original, &staged.location)?, bytes)?;
        Ok(staged)
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn location(&self) -> &Path {
        &self.location
    }

    pub fn set_times(&self, times: FileTimes) -> io::Result<()> {
        if times == FileTimes::default() {
            return Ok(());
        }
        set_times(&self.location, times)
    }

    pub fn overwrite(mut self, target: &Path) -> io::Result<()> {
        when_free(|| fs::rename(&self.location, target))?;
        self.location = PathBuf::new();
        Ok(())
    }

    pub fn place(mut self, target: &Path) -> io::Result<()> {
        rename_exclusive(&self.location, target)?;
        self.location = PathBuf::new();
        Ok(())
    }

    /// Replaces `target` if it still holds `expected`.
    pub fn replace(self, target: &Path, expected: Revision) -> io::Result<Replaced> {
        let _turn = cache::lock_file(&self.writes)?;
        let current = Revision::of(&lookup::read(target)?);
        if current != expected {
            return Ok(Replaced::Superseded(current));
        }
        self.swap(target, expected)
    }

    /// The files trade places in one step, so a write by a program that does not use the lock is
    /// found after the swap and put back.
    pub fn swap(mut self, target: &Path, expected: Revision) -> io::Result<Replaced> {
        if !exchange(&self.location, target)? {
            when_free(|| fs::rename(&self.location, target))?;
            self.location = PathBuf::new();
            return Ok(Replaced::Done);
        }

        let displaced = fs::read(&self.location).map(|bytes| Revision::of(&bytes));
        if displaced.as_ref().is_ok_and(|found| *found == expected) {
            return Ok(Replaced::Done);
        }
        let restored = self.restore(target, displaced);
        if restored.is_err() {
            self.location = PathBuf::new();
        }
        restored
    }

    fn restore(&self, target: &Path, displaced: io::Result<Revision>) -> io::Result<Replaced> {
        exchange(&self.location, target)?;
        let returned = Revision::of(&fs::read(&self.location)?);
        if returned != self.revision {
            exchange(&self.location, target)?;
            return Ok(Replaced::Superseded(returned));
        }
        displaced.map(Replaced::Superseded)
    }
}

/// On Android a crash can leave an empty note whose text is only here, so that text is kept.
const PLACING_CAN_STOP_HALFWAY: bool = cfg!(target_os = "android");

fn clear(folder: &Path, recovered: &Recovered) -> io::Result<()> {
    create_config_folder(folder)?;
    for entry in fs::read_dir(folder)? {
        clear_leftover(&entry?.path(), recovered)?;
    }
    Ok(())
}

fn clear_leftover(location: &Path, recovered: &Recovered) -> io::Result<()> {
    let name = location
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let revision = Revision::of(&fs::read(location)?).to_string();
    let never_placed = name
        .split_once('-')
        .is_some_and(|(_, created_for)| created_for == revision);
    if never_placed && !PLACING_CAN_STOP_HALFWAY {
        return fs::remove_file(location);
    }
    let kept = recovered.keep(location, &name)?;
    log::warn!("kept a version left by a crash as {kept:?}");
    Ok(())
}

impl Drop for Staged {
    fn drop(&mut self) {
        let location = mem::take(&mut self.location);
        if location.as_os_str().is_empty() {
            return;
        }
        match when_free(|| fs::remove_file(&location)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                log::warn!("could not remove {}: {error}", location.display());
            }
            _ => {}
        }
    }
}

pub(crate) fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    if rename_with(from, to, rustix::fs::RenameFlags::NOREPLACE)? {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    if from.is_file() {
        return rename_file_exclusive(from, to);
    }
    match lookup::metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => when_free(|| fs::rename(from, to)),
        Err(error) => Err(error),
    }
}

/// Changes only which letters of a name are capitals.
#[cfg(not(target_os = "android"))]
pub(crate) fn rename_case(from: &Path, to: &Path) -> io::Result<()> {
    when_free(|| fs::rename(from, to))
}

/// The storage that Android apps share answers this rename with success and keeps the old name, or
/// refuses it for a folder. A name in between makes two real renames.
#[cfg(target_os = "android")]
pub(crate) fn rename_case(from: &Path, to: &Path) -> io::Result<()> {
    let mut between = std::ffi::OsString::from("renaming-");
    between.push(to.file_name().unwrap_or_default());
    let between = to.with_file_name(between);
    rename_exclusive(from, &between)?;
    rename_exclusive(&between, to).inspect_err(|_| {
        if let Err(error) = rename_exclusive(&between, from) {
            log::warn!("a file is left as {}: {error}", between.display());
        }
    })
}

/// The storage that Android apps share has no rename that spares the target. An empty file takes the
/// name first, so a program that creates the same file finds it there, or is found.
#[cfg(any(target_os = "android", test))]
fn rename_file_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    let placeholder = lookup(|| File::create_new(to))?;
    when_free(|| fs::rename(from, to)).inspect_err(|_| {
        let still_empty = placeholder.metadata().is_ok_and(|found| found.len() == 0);
        if still_empty && let Err(error) = fs::remove_file(to) {
            log::warn!("could not remove {}: {error}", to.display());
        }
    })
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
fn exchange(left: &Path, right: &Path) -> io::Result<bool> {
    rename_with(left, right, rustix::fs::RenameFlags::EXCHANGE)
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
fn exchange(_: &Path, _: &Path) -> io::Result<bool> {
    Ok(false)
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
fn rename_with(from: &Path, to: &Path, flags: rustix::fs::RenameFlags) -> io::Result<bool> {
    use rustix::{
        fs::{CWD, renameat_with},
        io::Errno,
    };

    lookup(|| match renameat_with(CWD, from, CWD, to, flags) {
        Ok(()) => Ok(true),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => Ok(false),
        Err(error) => Err(error.into()),
    })
}

pub(crate) fn set_times(location: &Path, times: FileTimes) -> io::Result<()> {
    let mut new = fs::FileTimes::new();
    if let Some(modified) = times.modified {
        new = new.set_modified(modified);
    }
    if let Some(created) = times.created {
        new = with_creation_time(new, created);
    }
    let file = OpenOptions::new().write(true).open(location)?;
    file.set_times(new)?;
    file.sync_all()
}

#[cfg(any(target_vendor = "apple", windows))]
fn with_creation_time(times: fs::FileTimes, created: SystemTime) -> fs::FileTimes {
    #[cfg(target_vendor = "apple")]
    use std::os::darwin::fs::FileTimesExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;

    times.set_created(created)
}

#[cfg(not(any(target_vendor = "apple", windows)))]
fn with_creation_time(times: fs::FileTimes, _: SystemTime) -> fs::FileTimes {
    times
}

#[cfg(any(target_vendor = "apple", windows))]
fn copy_creation_time(original: &Path, copy: &File) -> io::Result<()> {
    let created = lookup::metadata(original)?.created()?;
    copy.set_times(with_creation_time(fs::FileTimes::new(), created))
}

#[cfg(not(any(target_vendor = "apple", windows)))]
fn copy_creation_time(_: &Path, _: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use tempfile::TempDir;

    use super::*;

    fn setup(content: &str) -> (TempDir, Staging, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let staging = Staging::open(
            folder.path().join("staging"),
            &Recovered::new(folder.path().join("recovered")),
        )
        .unwrap();
        let target = folder.path().join("note.md");
        fs::write(&target, content).unwrap();
        (folder, staging, target)
    }

    fn staged_files(staging: &Staging) -> usize {
        fs::read_dir(&staging.folder).unwrap().count()
    }

    #[test]
    fn a_file_that_is_there_already_is_not_replaced() {
        let (folder, _, target) = setup("theirs");
        let ours = folder.path().join("ours.md");
        fs::write(&ours, "ours").unwrap();

        let refused = rename_file_exclusive(&ours, &target).unwrap_err();

        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(&ours).unwrap(), "ours");
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    #[test]
    fn an_external_write_between_check_and_swap_survives() {
        for in_place in [true, false] {
            let (folder, staging, target) = setup("base");
            let staged = staging.new_version(&target, b"ours").unwrap();
            if in_place {
                fs::write(&target, "theirs").unwrap();
            } else {
                let temporary = folder.path().join("other-editor.tmp");
                fs::write(&temporary, "theirs").unwrap();
                fs::rename(temporary, &target).unwrap();
            }

            let replaced = staged.swap(&target, Revision::of(b"base")).unwrap();

            assert!(matches!(
                replaced,
                Replaced::Superseded(revision) if revision == Revision::of(b"theirs")
            ));
            assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
            assert_eq!(staged_files(&staging), 0);
        }
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    #[test]
    fn a_crash_after_the_swap_keeps_the_version_of_the_other_program() {
        let (folder, staging, target) = setup("theirs");
        let staged = staging.new_version(&target, b"ours").unwrap();
        assert!(exchange(&staged.location, &target).unwrap());
        mem::forget(staged);
        mem::forget(staging.new_file(b"never placed").unwrap());

        let recovered = folder.path().join("recovered");
        let staging = Staging::open(
            folder.path().join("staging"),
            &Recovered::new(recovered.clone()),
        )
        .unwrap();

        let kept: Vec<_> = fs::read_dir(&recovered)
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect();
        assert_eq!(kept, ["theirs"]);
        assert_eq!(staged_files(&staging), 0);
    }

    #[test]
    fn a_target_deleted_before_the_swap_is_not_recreated() {
        let (_folder, staging, target) = setup("base");
        let staged = staging.new_version(&target, b"ours").unwrap();
        fs::remove_file(&target).unwrap();
        let error = staged
            .replace(&target, Revision::of(b"base"))
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!target.exists());
    }

    #[test]
    fn place_never_overwrites() {
        let (_folder, staging, target) = setup("theirs");
        let error = staging
            .new_file(b"ours")
            .unwrap()
            .place(&target)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
        assert_eq!(staged_files(&staging), 0);
    }

    #[test]
    fn a_deleted_staging_folder_is_recreated() {
        let (_folder, staging, target) = setup("base");
        fs::remove_dir_all(&staging.folder).unwrap();
        let staged = staging.new_version(&target, b"ours").unwrap();
        staged.replace(&target, Revision::of(b"base")).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "ours");
    }

    #[test]
    fn guests_that_write_first_at_the_same_time_all_succeed() {
        let root = tempfile::tempdir().unwrap();
        for round in 0..8 {
            let folder = root.path().join(round.to_string());
            let start = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        let staging = Staging::for_guest(folder.clone());
                        start.wait();
                        drop(staging.new_file(b"text").unwrap());
                    });
                }
            });
        }
    }
}
