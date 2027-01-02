use language::Text;
use std::{
    collections::HashMap,
    mem,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use notes_index::in_parallel;
use parking_lot::Mutex;
use vault::{Arrivals, VaultPath};

use crate::{Findings, ImportError, Incoming, LeftOut, LeftOutReason, Plan, Target};

/// Files that come into the vault together, so that its index and its sync do not start again for
/// each of them.
const MOST_TOGETHER: usize = 256;
const LONGEST_WAIT: Duration = Duration::from_millis(500);

/// What an import did.
#[derive(Debug)]
pub struct Import {
    pub folder: VaultPath,
    pub notes: usize,
    pub attachments: usize,
    pub databases: usize,
    /// How many came before, and were left as they are.
    pub here: usize,
    /// How many came before, were gone, and are here again.
    pub came_back: usize,
    /// What did not have its turn, by its path in the other app.
    pub missing: Vec<String>,
    pub left_out: Vec<LeftOut>,
    /// What is different here, in words.
    pub findings: Findings<Text>,
    /// The note that says all of this.
    pub report: Option<VaultPath>,
    /// Why it stopped before the end. What came until then stays.
    pub stopped: Option<ImportError>,
}

/// What came of writing a file: something to keep about it, and the files without which a note is not
/// complete. A reason stops only that file, and an error the whole import.
pub type Written<T> = Result<Result<(T, Vec<VaultPath>), LeftOutReason>, ImportError>;

/// A file on its way.
enum Turn<T> {
    Waiting,
    /// It is written, but not in the vault.
    Written(Arrived<T>),
    Over,
}

struct Arrived<T> {
    file: usize,
    location: PathBuf,
    value: T,
    needs: Vec<usize>,
}

struct Batch<T> {
    files: Vec<Arrived<T>>,
    since: Instant,
}

struct Run<'a, F, T, W> {
    target: &'a Target,
    plan: &'a Plan,
    files: &'a [F],
    write: W,
    arrivals: Arrivals,
    places: HashMap<&'a VaultPath, usize>,
    turns: Vec<Mutex<Turn<T>>>,
    batch: Mutex<Batch<T>>,
    /// Held while a batch goes into the vault, so that an earlier one is there first.
    placed: Mutex<Vec<(usize, T)>>,
    left_out: Mutex<Vec<LeftOut>>,
    failure: Mutex<Option<ImportError>>,
    has_failed: AtomicBool,
}

impl Target {
    /// Brings the files of `plan` that are not here. A note comes whole, after the files that it
    /// shows, or not at all, and nothing in the vault is replaced. When this is cancelled or fails,
    /// what came until then stays.
    ///
    /// `write` puts one file at a location where nothing is yet, on many threads at once. `folders`
    /// are those of the other app, also the empty ones. The values that `write` answered come back for
    /// the files that are in the vault now.
    pub fn bring<F: Incoming, T: Send>(
        &self,
        plan: &Plan,
        files: &[F],
        folders: &[VaultPath],
        write: impl Fn(&F, &Path) -> Written<T> + Sync,
    ) -> Result<(Import, Vec<T>), ImportError> {
        let places = files.iter().enumerate();
        let places = places.map(|(index, file)| (file.path(), index)).collect();
        let is_new = |index: &usize| !plan.here.contains(files[*index].path());
        let (notes, others): (Vec<_>, Vec<_>) = (0..files.len())
            .filter(is_new)
            .partition(|index| files[*index].path().is_markdown());
        let order = [notes, others].concat();
        self.progress.expect(order.len());
        self.record.begin(&self.folder)?;
        let run = Run {
            target: self,
            plan,
            files,
            write,
            arrivals: self.vault.arrivals()?,
            places,
            turns: files.iter().map(|_| Mutex::new(Turn::Waiting)).collect(),
            batch: Mutex::new(Batch {
                files: Vec::new(),
                since: Instant::now(),
            }),
            placed: Mutex::default(),
            left_out: Mutex::default(),
            failure: Mutex::default(),
            has_failed: AtomicBool::new(false),
        };
        in_parallel(&order, |file| run.bring(*file));
        run.place(run.placed.lock());

        let missing = order.iter();
        let missing = missing.filter(|file| !matches!(*run.turns[**file].lock(), Turn::Over));
        let mut missing: Vec<_> = missing
            .map(|file| files[*file].path().as_str().to_owned())
            .collect();
        missing.sort();
        let stopped = run.failure.into_inner();
        let mut stopped =
            stopped.or_else(|| (!missing.is_empty()).then_some(ImportError::Cancelled));
        if stopped.is_none() && plan.here.is_empty() {
            stopped = self.make(folders).err();
        }
        let mut import = Import {
            folder: self.folder.clone(),
            notes: 0,
            attachments: 0,
            databases: 0,
            here: plan.here.len(),
            came_back: 0,
            missing,
            left_out: run.left_out.into_inner(),
            findings: Findings::default(),
            report: None,
            stopped,
        };
        let mut placed = run.placed.into_inner();
        placed.sort_unstable_by_key(|(file, _)| *file);
        for (file, _) in &placed {
            let path = files[*file].path();
            match path.is_markdown() {
                true => import.notes += 1,
                false => import.attachments += 1,
            }
            import.came_back += usize::from(plan.gone.contains(path));
        }
        Ok((import, placed.into_iter().map(|(_, value)| value).collect()))
    }

    /// Makes the folders that no file made.
    fn make(&self, folders: &[VaultPath]) -> Result<(), ImportError> {
        for folder in folders {
            let folder = self.folder.resolve(folder.as_str());
            let folder = folder.map_err(notes_index::IncomingError::from)?;
            if !self.vault.snapshot().contains(&folder) {
                self.vault.create_folder(&folder)?;
            }
        }
        Ok(())
    }
}

impl<F: Incoming, T: Send, W: Fn(&F, &Path) -> Written<T> + Sync> Run<'_, F, T, W> {
    fn is_stopped(&self) -> bool {
        self.has_failed.load(Ordering::Relaxed) || self.target.progress.is_cancelled()
    }

    fn fail(&self, error: ImportError) {
        self.failure.lock().get_or_insert(error);
        self.has_failed.store(true, Ordering::Relaxed);
    }

    /// Writes a file and all that it needs, and only then lets them into the vault.
    fn bring(&self, file: usize) {
        for needed in self.write(file) {
            self.write(needed);
        }
        if self.is_stopped() {
            return;
        }
        let is_full = {
            let mut batch = self.batch.lock();
            self.take(file, &mut batch.files);
            batch.files.len() >= MOST_TOGETHER || batch.since.elapsed() >= LONGEST_WAIT
        };
        if is_full && let Some(placed) = self.placed.try_lock() {
            self.place(placed);
        }
    }

    /// Writes a file, unless that is done, and answers what it needs.
    fn write(&self, file: usize) -> Vec<usize> {
        if self.is_stopped() {
            return Vec::new();
        }
        // Another note that needs the same file waits here.
        let mut turn = self.turns[file].lock();
        if !matches!(*turn, Turn::Waiting) {
            return Vec::new();
        }
        let location = self.arrivals.next_location();
        let written = (self.write)(&self.files[file], &location);
        *turn = match written {
            Ok(Ok((value, needs))) => {
                let needs = needs.iter().filter_map(|path| self.places.get(path));
                let needs = needs.filter(|need| {
                    **need != file && !self.plan.here.contains(self.files[**need].path())
                });
                Turn::Written(Arrived {
                    file,
                    location,
                    value,
                    needs: needs.copied().collect(),
                })
            }
            Ok(Err(reason)) => {
                self.leave_out(file, reason);
                Turn::Over
            }
            Err(error) => {
                self.fail(error);
                Turn::Waiting
            }
        };
        self.target.progress.advance();
        match &*turn {
            Turn::Written(arrived) => arrived.needs.clone(),
            _ => Vec::new(),
        }
    }

    /// Puts a file into the batch, after what it needs.
    fn take(&self, file: usize, batch: &mut Vec<Arrived<T>>) {
        let taken = mem::replace(&mut *self.turns[file].lock(), Turn::Over);
        if let Turn::Written(arrived) = taken {
            for needed in &arrived.needs {
                let taken = mem::replace(&mut *self.turns[*needed].lock(), Turn::Over);
                if let Turn::Written(needed) = taken {
                    batch.push(needed);
                }
            }
            batch.push(arrived);
        }
    }

    fn place(&self, mut placed: parking_lot::MutexGuard<'_, Vec<(usize, T)>>) {
        let arrived = {
            let mut batch = self.batch.lock();
            batch.since = Instant::now();
            mem::take(&mut batch.files)
        };
        if arrived.is_empty() {
            return;
        }
        let place_of = |file: usize| self.plan.links.place(self.files[file].path());
        let files: Vec<_> = arrived
            .iter()
            .filter_map(|one| Some((one.location.clone(), place_of(one.file)?.clone())))
            .collect();
        let keys: Vec<_> = arrived
            .iter()
            .map(|one| self.files[one.file].key())
            .collect();
        let going = keys.iter().zip(&files);
        let going = going.map(|(key, (_, place))| (&**key, place));
        if let Err(error) = self.target.record.add(going) {
            for one in arrived {
                self.leave_out(one.file, LeftOutReason::NotWritten(error.to_string()));
            }
            return self.fail(error);
        }
        let results = self.arrivals.place(&files);
        let mut failed = Vec::new();
        for ((one, key), result) in arrived.into_iter().zip(keys).zip(results) {
            let reason = match result {
                Ok(()) => {
                    placed.push((one.file, one.value));
                    continue;
                }
                Err(vault::Error::AlreadyExists(_)) => LeftOutReason::DuplicateName,
                Err(error) => LeftOutReason::NotWritten(error.to_string()),
            };
            failed.push(key.into_owned());
            self.leave_out(one.file, reason);
        }
        if let Err(error) = self.target.record.remove(failed) {
            self.fail(error);
        }
    }

    fn leave_out(&self, file: usize, reason: LeftOutReason) {
        let path = self.files[file].path().as_str().to_owned();
        self.left_out.lock().push(LeftOut { path, reason });
    }
}
