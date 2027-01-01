use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use import::{ImportError, LeftOut, LeftOutReason};
use parking_lot::Mutex;
use zip::{DateTime, ZipArchive, result::ZipError};

/// What any archive may hold, however small it is.
const ALWAYS_ALLOWED: u64 = 1 << 30;
/// Notion's pages get some twenty times smaller in an archive, and pictures hardly at all. Deflate can
/// make zeros a thousand times smaller, which only an archive made to do harm has use for.
const MOST_GROWTH: u64 = 100;
/// More folders than this inside each other are not a name that a disk takes.
const MOST_FOLDERS: usize = 64;

/// How many more bytes may come out of an archive. What the archive says about its sizes is not
/// trusted: this counts what really comes.
pub(crate) struct Allowance(AtomicU64);

/// An archive gave more than its [`Allowance`].
#[derive(Debug, thiserror::Error)]
#[error("the archive holds too much")]
struct Exceeded;

impl Allowance {
    pub(crate) fn for_archive(size: u64) -> Self {
        let most = size.saturating_mul(MOST_GROWTH);
        Self(AtomicU64::new(most.saturating_add(ALWAYS_ALLOWED)))
    }

    fn take(&self, bytes: usize) -> io::Result<()> {
        let take = |left: u64| left.checked_sub(bytes as u64);
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, take)
            .map(|_| ())
            .map_err(|_| io::Error::other(Exceeded))
    }
}

pub(crate) fn is_exceeded(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Exceeded>())
}

struct Counted<'a, R> {
    reader: R,
    allowance: &'a Allowance,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buffer)?;
        self.allowance.take(count)?;
        Ok(count)
    }
}

pub(crate) struct Archive(Mutex<ZipArchive<BufReader<File>>>);

/// A file in an [`Archive`].
#[derive(Debug)]
pub(crate) struct Entry {
    index: usize,
    /// With `/` between its parts, which are all names.
    pub path: String,
    pub size: u64,
    checksum: u32,
    /// The year in which it was exported, when the archive says so.
    pub year: Option<i16>,
}

impl Entry {
    /// Whether two files of one path are the same, so that one of them is enough.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        (self.size, self.checksum) == (other.size, other.checksum)
    }
}

/// An archive without times says 1980.
fn exported_in(time: Option<DateTime>) -> Option<i16> {
    let year = time.map(|time| time.year()).filter(|year| *year > 1980)?;
    i16::try_from(year).ok()
}

impl Archive {
    pub(crate) fn open(file: File) -> Result<Self, ZipError> {
        Ok(Self(Mutex::new(ZipArchive::new(BufReader::new(file))?)))
    }

    /// The files, and those that cannot come.
    pub(crate) fn entries(&self) -> Result<(Vec<Entry>, Vec<LeftOut>), ZipError> {
        let archive = &mut *self.0.lock();
        let mut entries = Vec::with_capacity(archive.len());
        let mut left_out = Vec::new();
        for index in 0..archive.len() {
            let file = archive.by_index_raw(index)?;
            // Notion writes UTF-8 without saying so, and `name` would read another encoding then.
            let name = match std::str::from_utf8(file.name_raw()) {
                Ok(name) => name.to_owned(),
                Err(_) => file.name()?.into_owned(),
            };
            let path = name.replace('\\', "/");
            let is_folder = file.is_dir() || path.ends_with('/');
            let is_hidden = |part: &str| part.starts_with('.') && !matches!(part, "." | "..");
            if is_folder
                || path
                    .split('/')
                    .any(|part| is_hidden(part) || part == "__MACOSX")
            {
                continue;
            }
            let is_name = |part: &str| !matches!(part, "" | "." | "..");
            let reason = if file.is_symlink() {
                Some(LeftOutReason::Symlink)
            } else if !path.split('/').all(is_name) || path.split('/').count() > MOST_FOLDERS {
                Some(LeftOutReason::UnsupportedName)
            } else if file.encrypted() {
                let reason = "it has a password".to_owned();
                Some(LeftOutReason::Unreadable(reason))
            } else {
                None
            };
            match reason {
                Some(reason) => left_out.push(LeftOut { path, reason }),
                None => entries.push(Entry {
                    index,
                    path,
                    size: file.size(),
                    checksum: file.crc32(),
                    year: exported_in(file.last_modified()),
                }),
            }
        }
        Ok((entries, left_out))
    }

    /// Reads at most `most` bytes from the start of a file.
    pub(crate) fn read(
        &self,
        entry: &Entry,
        most: u64,
        allowance: &Allowance,
    ) -> io::Result<Vec<u8>> {
        let archive = &mut *self.0.lock();
        let reader = archive.by_index(entry.index).map_err(io::Error::from)?;
        let mut bytes = Vec::new();
        let mut reader = Counted { reader, allowance }.take(most);
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Writes a file to `target`, where nothing is yet.
    pub(crate) fn copy(
        &self,
        entry: &Entry,
        target: &Path,
        allowance: &Allowance,
    ) -> Result<Result<(), LeftOutReason>, ImportError> {
        let failed = |error| ImportError::write(target, error);
        let mut file = File::create(target).map_err(failed)?;
        let Err(error) = self.copy_to(entry, &mut file, allowance) else {
            return Ok(Ok(()));
        };
        drop(file);
        match error {
            CopyError::Write(error) => Err(failed(error)),
            CopyError::Read(error) if is_exceeded(&error) => Err(ImportError::TooLarge),
            CopyError::Read(error) => {
                std::fs::remove_file(target).map_err(failed)?;
                Ok(Err(LeftOutReason::Unreadable(error.to_string())))
            }
        }
    }

    /// An archive that is a file of this one.
    pub(crate) fn inner(&self, entry: &Entry, allowance: &Allowance) -> Result<Self, ZipError> {
        let mut file = tempfile::tempfile()?;
        match self.copy_to(entry, &mut file, allowance) {
            Ok(()) => {}
            Err(CopyError::Read(error) | CopyError::Write(error)) => return Err(error.into()),
        }
        file.seek(SeekFrom::Start(0))?;
        Self::open(file)
    }

    fn copy_to(
        &self,
        entry: &Entry,
        target: &mut File,
        allowance: &Allowance,
    ) -> Result<(), CopyError> {
        let archive = &mut *self.0.lock();
        let reader = archive.by_index(entry.index);
        let reader = reader.map_err(|error| CopyError::Read(error.into()))?;
        let mut reader = Counted { reader, allowance };
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = match reader.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(CopyError::Read(error)),
            };
            let written = target.write_all(&buffer[..count]);
            written.map_err(CopyError::Write)?;
        }
    }
}

enum CopyError {
    Read(io::Error),
    Write(io::Error),
}

#[cfg(test)]
mod tests {
    use zip::write::{SimpleFileOptions, ZipWriter};

    use super::*;

    #[test]
    #[allow(clippy::unwrap_used, reason = "a test")]
    fn an_archive_gives_no_more_than_allowed_whatever_it_says() {
        let mut file = tempfile::tempfile().unwrap();
        let mut writer = ZipWriter::new(&mut file);
        let options = SimpleFileOptions::default();
        writer.start_file("zeros", options).unwrap();
        writer.write_all(&vec![0; 1 << 20]).unwrap();
        writer.finish().unwrap();
        let archive = Archive::open(file).unwrap();
        let (entries, _) = archive.entries().unwrap();

        let allowance = Allowance(AtomicU64::new(3 << 19));
        assert!(archive.read(&entries[0], u64::MAX, &allowance).is_ok());
        let error = archive.read(&entries[0], u64::MAX, &allowance).unwrap_err();
        assert!(is_exceeded(&error));
        let folder = tempfile::tempdir().unwrap();
        let copied = archive.copy(&entries[0], &folder.path().join("x"), &allowance);
        assert!(matches!(copied, Err(ImportError::TooLarge)));
    }
}
