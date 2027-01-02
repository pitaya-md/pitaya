use language::tr;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use markdown::{Document, Patch, Replacement};
use serde::{Deserialize, Serialize};
use vault::{
    CacheLock, FileName, NameError, Revision, StatePath, StatePathError, Vault, VaultPath,
};

use crate::{
    Bookmarks, Snapshot,
    extract::read_note,
    index::is_canvas,
    moves::{Move, Moves},
    relink::{
        FilesChange, HeadingChange, Place, Relinking, UnwritableLink, destination_to_restore,
    },
    snapshot::FileId,
    update::moved,
};

const JOURNAL: &str = "cache/rename.json";
const JOURNAL_VERSION: u32 = 1;
const LOCK: &str = "rename";
/// Every write waits for the disk, so more than one at a time saves most of that.
const MOST_THREADS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
    #[error(transparent)]
    Name(#[from] NameError),
    /// Links in the notes that wait would be missed.
    #[error("{}", tr!("{waiting} notes are not in the index yet"))]
    IndexBehind { waiting: usize },
    #[error("{}", tr!("an earlier rename did not finish"))]
    Unfinished,
    #[error("{}", tr!("the note has no heading in line {line}"))]
    NoHeading { line: usize },
    #[error("{}", tr!("a heading needs one line of text"))]
    InvalidHeading,
}

/// A rename that did not happen yet, with every change that keeps the links right.
pub struct RenamePlan {
    moves: Option<Moves>,
    relinking: Relinking,
    edits: Vec<NoteEdit>,
    unwritable: Vec<UnwritableLink>,
}

/// The change to one note.
#[derive(Clone, Debug)]
pub struct NoteEdit {
    old_path: VaultPath,
    path: VaultPath,
    text: Arc<str>,
    revision: Revision,
    patch: Patch,
}

/// What became of a rename.
#[derive(Debug, Default)]
pub struct RenameReport {
    /// The notes with changed links, at their new paths.
    pub updated: Vec<VaultPath>,
    /// Notes that keep links to the old name, because they changed meanwhile or cannot be written.
    pub failed: Vec<FailedEdit>,
    /// Links for which no text exists that leads to the new name.
    pub unwritable: Vec<UnwritableLink>,
}

#[derive(Debug)]
pub struct FailedEdit {
    pub path: VaultPath,
    pub reason: FailedEditReason,
}

#[derive(Debug, thiserror::Error)]
pub enum FailedEditReason {
    #[error("{}", tr!("the note changed before the rename could finish"))]
    Changed,
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

/// On disk while a rename is under way, so that the next start can finish it.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Journal {
    version: u32,
    files: Option<Move>,
    /// The moves after the first one.
    then: Vec<Move>,
    notes: Vec<JournalNote>,
}

#[derive(Clone, Serialize, Deserialize)]
struct JournalNote {
    path: VaultPath,
    /// The hashes of the text before and after the change.
    before: String,
    after: String,
    replacements: Vec<JournalReplacement>,
}

#[derive(Clone, Serialize, Deserialize)]
struct JournalReplacement {
    start: usize,
    end: usize,
    text: String,
}

impl NoteEdit {
    /// Where the note is after the rename.
    pub fn path(&self) -> &VaultPath {
        &self.path
    }

    /// The text for which the patch was made.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn patch(&self) -> &Patch {
        &self.patch
    }
}

impl Snapshot {
    /// Finds every link that a rename or a move of a file or folder would break or lead elsewhere.
    /// Reads those notes and changes nothing.
    pub fn plan_rename(
        &self,
        vault: &Vault,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<RenamePlan, RenameError> {
        self.plan_moves(vault, Moves::one(from.clone(), to.clone()))
    }

    /// The same for all that moves in one rename.
    pub fn plan_moves(&self, vault: &Vault, moves: Moves) -> Result<RenamePlan, RenameError> {
        self.require_complete()?;
        let mut files = BTreeSet::new();
        let mut after = self.clone();
        for Move { from, to } in moves.iter() {
            let moving = after.files_within(from).into_iter().map(|(_, id)| id);
            let moving: BTreeSet<_> = moving.collect();
            if after.id(to).is_some_and(|other| !moving.contains(&other)) {
                return Err(vault::Error::AlreadyExists(to.clone()).into());
            }
            after.move_files(from, to);
            files.extend(moving);
        }
        let sources = self.sources_to_relink(&after, &files);
        let relinking = Relinking::Files(Box::new(FilesChange {
            before: self.clone(),
            after,
        }));
        let sources = sources.into_iter().filter_map(|id| {
            let path = self.file(id)?.path.clone();
            Some((moves.target(&path), path))
        });
        let sources: Vec<_> = sources.collect();
        let (edits, unwritable) = plan_edits(vault, &relinking, &sources)?;
        Ok(RenamePlan {
            moves: Some(moves),
            relinking,
            edits,
            unwritable,
        })
    }

    /// An earlier text of a note, from before `moves`, with links that lead to where the files are
    /// now. Each move goes from a place of that time to one of today, in any order, so two notes
    /// may have traded places. The note itself may be among what moved.
    pub fn follow_moves(&self, moves: &[Move], note: &VaultPath, text: &str) -> String {
        let back = moves.iter().flat_map(|Move { from, to }| {
            let files = self.files_within(to).into_iter();
            files.filter_map(move |(path, id)| Some((id, moved(&path, to, from)?)))
        });
        let back: Vec<_> = back.collect();
        let mut before = self.clone();
        for (index, (id, _)) in back.iter().enumerate() {
            // Out of the way of the others. The index has no file there.
            if let Ok(aside) = VaultPath::parse(&format!(".pitaya/moved/{index}.md")) {
                before.move_file(*id, &aside);
            }
        }
        for (id, path) in &back {
            before.move_file(*id, path);
        }
        let old_path = moves
            .iter()
            .find_map(|Move { from, to }| moved(note, to, from))
            .unwrap_or_else(|| note.clone());
        let relinking = Relinking::Files(Box::new(FilesChange {
            before,
            after: self.clone(),
        }));
        let place = Place {
            before: &old_path,
            after: note,
        };
        relinking.patch(text, place).0.apply(text)
    }

    /// The notes with a link that needs another text after `moved` files went to where they are in
    /// `after`.
    fn sources_to_relink(&self, after: &Self, moved: &BTreeSet<FileId>) -> BTreeSet<FileId> {
        let names = moved.iter().flat_map(|id| {
            let name = |files: &Self| files.file(*id).map(|file| file.name().to_owned());
            [name(self), name(after)]
        });
        let names: BTreeSet<String> = names.flatten().collect();
        let mut sources = BTreeSet::new();
        for name in &names {
            for (target, notes) in self.targets_named(name) {
                if self.resolve(target) != after.resolve(target) {
                    sources.extend(notes.iter().copied());
                }
            }
        }
        sources.extend(moved);
        sources.retain(|id| {
            let (Some(old), Some(new)) = (self.file(*id), after.file(*id)) else {
                return false;
            };
            let place = Place {
                before: &old.path,
                after: &new.path,
            };
            old.note().is_some_and(|note| {
                note.links().any(|link| {
                    destination_to_restore(self, after, link.syntax, link.target, place).is_some()
                })
            })
        });
        sources
    }

    /// Finds every link to a heading that a new text for the heading would break. The plan has the
    /// change to the heading too.
    pub fn plan_heading_rename(
        &self,
        vault: &Vault,
        path: &VaultPath,
        line: usize,
        text: &str,
    ) -> Result<RenamePlan, RenameError> {
        self.require_complete()?;
        let text = text.trim();
        if text.is_empty() || text.contains(['\n', '\r']) {
            return Err(RenameError::InvalidHeading);
        }
        let missing = RenameError::NoHeading { line };
        let note = vault.read(path)?;
        let (Some(id), Ok(document)) = (self.id(path), Document::parse(&note.text)) else {
            return Err(missing);
        };
        let mut headings = document.headings().enumerate();
        let Some((place, heading)) = headings.find(|(_, heading)| heading.line() == line) else {
            return Err(missing);
        };
        let renaming = Replacement {
            range: heading.resolve(heading.text),
            text: text.to_owned(),
        };
        let renamed = Patch::new([renaming.clone()]).unwrap_or_default();
        let read = |source: &str| read_note(source).ok_or(RenameError::NoHeading { line });
        let before = read(&note.text)?;
        let after = read(&renamed.apply(&note.text))?;
        if after.headings.len() != before.headings.len() {
            return Err(RenameError::InvalidHeading);
        }
        let relinking = Relinking::Heading(Box::new(HeadingChange {
            files: self.clone(),
            note: id,
            before,
            after,
            heading: place,
            renaming,
        }));
        let backlinks = self.backlinks(path).into_iter().map(|links| links.source);
        let sources: Vec<_> = std::iter::once(path)
            .chain(backlinks)
            .map(|path| (path.clone(), path.clone()))
            .collect();
        let (edits, unwritable) = plan_edits(vault, &relinking, &sources)?;
        Ok(RenamePlan {
            moves: None,
            relinking,
            edits,
            unwritable,
        })
    }

    fn require_complete(&self) -> Result<(), RenameError> {
        match self.waiting {
            0 => Ok(()),
            waiting => Err(RenameError::IndexBehind { waiting }),
        }
    }
}

/// Reads the notes at `sources`, which are pairs of a new and an old path, and keeps those that
/// change.
fn plan_edits(
    vault: &Vault,
    relinking: &Relinking,
    sources: &[(VaultPath, VaultPath)],
) -> Result<(Vec<NoteEdit>, Vec<UnwritableLink>), RenameError> {
    let mut edits = Vec::new();
    let mut unwritable = Vec::new();
    let planned = in_parallel(sources, |(path, old_path)| {
        plan_edit(vault, relinking, old_path, path, old_path)
    });
    for ((path, _), planned) in sources.iter().zip(planned) {
        let (edit, links) = match planned {
            Err(error) if is_canvas(path) => {
                log::warn!("the links of {path} are not updated: {error}");
                continue;
            }
            planned => planned?,
        };
        unwritable.extend(links);
        edits.extend(Some(edit).filter(|edit| !edit.patch.is_empty()));
    }
    Ok((edits, unwritable))
}

/// Plans the change to the note that now is at `location`.
fn plan_edit(
    vault: &Vault,
    relinking: &Relinking,
    location: &VaultPath,
    path: &VaultPath,
    old_path: &VaultPath,
) -> Result<(NoteEdit, Vec<UnwritableLink>), vault::Error> {
    let note = vault.read(location)?;
    let place = Place {
        before: old_path,
        after: path,
    };
    let (patch, unwritable) = relinking.patch(&note.text, place);
    let edit = NoteEdit {
        old_path: old_path.clone(),
        path: path.clone(),
        text: note.text,
        revision: note.revision,
        patch,
    };
    Ok((edit, unwritable))
}

impl RenamePlan {
    /// The notes that change, so that the app can save or lock the ones that are open.
    pub fn edits(&self) -> &[NoteEdit] {
        &self.edits
    }

    /// Links that will not lead to the new name.
    pub fn unwritable(&self) -> &[UnwritableLink] {
        &self.unwritable
    }

    /// Renames the file and changes the links. Nothing happens when the rename itself fails. A note
    /// that another program changed since the plan is planned again once.
    pub fn apply(self, vault: &Vault) -> Result<RenameReport, RenameError> {
        self.apply_with_progress(vault, |_| {})
    }

    /// Does the same, and says after each note how many are written.
    pub fn apply_with_progress(
        self,
        vault: &Vault,
        on_progress: impl Fn(usize) + Sync,
    ) -> Result<RenameReport, RenameError> {
        let journal_path = StatePath::parse(JOURNAL)?;
        let _lock = lock(vault)?;
        if read_journal(vault, &journal_path)?.is_some() {
            return Err(RenameError::Unfinished);
        }
        let journal = Journal {
            version: JOURNAL_VERSION,
            files: self.moves.as_ref().map(|moves| moves.first.clone()),
            then: self
                .moves
                .iter()
                .flat_map(|moves| moves.then.clone())
                .collect(),
            notes: self.edits.iter().map(JournalNote::new).collect(),
        };
        vault.update_state(&journal_path, |stored| *stored = journal.clone())?;
        if let Some(moves) = &self.moves {
            if let Err(error) = moves.apply(vault) {
                vault.remove_state(&journal_path)?;
                return Err(error.into());
            }
            moves.iter().for_each(|step| follow_bookmarks(vault, step));
        }

        let mut report = RenameReport {
            unwritable: self.unwritable,
            ..RenameReport::default()
        };
        let count = AtomicUsize::new(0);
        let written = in_parallel(&self.edits, |edit| {
            let result = edit.write(vault, &self.relinking);
            on_progress(count.fetch_add(1, Ordering::Relaxed) + 1);
            result
        });
        for (edit, result) in self.edits.iter().zip(written) {
            report.add(&edit.path, result);
        }
        vault.remove_state(&journal_path)?;
        Ok(report)
    }
}

impl RenameReport {
    fn add(&mut self, path: &VaultPath, result: Result<(), FailedEditReason>) {
        match result {
            Ok(()) => self.updated.push(path.clone()),
            Err(reason) => self.failed.push(FailedEdit {
                path: path.clone(),
                reason,
            }),
        }
    }
}

impl NoteEdit {
    fn write(&self, vault: &Vault, relinking: &Relinking) -> Result<(), FailedEditReason> {
        let text = self.patch.apply(&self.text);
        match vault.edit(&self.path, self.revision, &text) {
            Err(vault::Error::Conflict { .. }) => {
                let (edit, _) =
                    plan_edit(vault, relinking, &self.path, &self.path, &self.old_path)?;
                let text = edit.patch.apply(&edit.text);
                vault.edit(&self.path, edit.revision, &text)?;
            }
            result => _ = result?,
        }
        Ok(())
    }
}

/// The files that a rename moved before the end of the process interrupted it. Whatever kept their
/// old paths can follow them before [`resume_rename`] does the rest.
pub fn interrupted_moves(vault: &Vault) -> Result<Vec<Move>, RenameError> {
    if !vault.location().join(".pitaya").join(JOURNAL).exists() {
        return Ok(Vec::new());
    }
    let journal = vault.read_state::<Journal>(&StatePath::parse(JOURNAL)?)?;
    let journal = journal.filter(|journal| journal.version == JOURNAL_VERSION);
    let files = vault.snapshot();
    let is_there = |path: &VaultPath| files.entry(path).is_some_and(|entry| entry.path() == path);
    let moves = journal
        .into_iter()
        .flat_map(|journal| journal.files.into_iter().chain(journal.then));
    Ok(moves
        .take_while(|step| is_there(&step.to) && !is_there(&step.from))
        .collect())
}

/// Finishes a rename that the end of the process interrupted. Call it after opening a vault and
/// before anyone edits its notes. Returns nothing when there is none, or when the file was not
/// renamed yet: then the vault is as it was before.
pub fn resume_rename(vault: &Vault) -> Result<Option<RenameReport>, RenameError> {
    let journal_path = StatePath::parse(JOURNAL)?;
    if !vault.location().join(".pitaya").join(JOURNAL).exists() {
        return Ok(None);
    }
    let _lock = lock(vault)?;
    let Some(journal) = read_journal(vault, &journal_path)? else {
        return Ok(None);
    };
    if let Some(files) = &journal.files {
        let snapshot = vault.snapshot();
        let is_renamed = |entry: &vault::Entry| *entry.path() == files.to;
        if !snapshot.entry(&files.to).is_some_and(is_renamed) {
            vault.remove_state(&journal_path)?;
            return Ok(None);
        }
        follow_bookmarks(vault, files);
        for step in &journal.then {
            if !snapshot.contains(&step.to)
                && let Err(error) = vault.rename(&step.from, &step.to)
            {
                log::warn!("{} keeps its name: {error}", step.from);
                continue;
            }
            follow_bookmarks(vault, step);
        }
    }
    let mut report = RenameReport::default();
    let written = in_parallel(&journal.notes, |note| note.write(vault));
    for (note, result) in journal.notes.iter().zip(written) {
        report.add(&note.path, result);
    }
    vault.remove_state(&journal_path)?;
    Ok(Some(report))
}

fn lock(vault: &Vault) -> Result<CacheLock, RenameError> {
    Ok(vault.lock_cache(&FileName::parse(LOCK)?)?)
}

/// A journal that this version cannot read is of no use, so it goes away.
fn read_journal(vault: &Vault, path: &StatePath) -> Result<Option<Journal>, RenameError> {
    let journal = match vault.read_state::<Journal>(path) {
        Ok(journal) => journal,
        Err(vault::Error::InvalidState { .. }) => Some(Journal::default()),
        Err(error) => return Err(error.into()),
    };
    match journal {
        Some(journal) if journal.version != JOURNAL_VERSION => {
            log::warn!("dropped the journal of an unfinished rename: it is not readable");
            vault.remove_state(path)?;
            Ok(None)
        }
        journal => Ok(journal),
    }
}

impl JournalNote {
    fn new(edit: &NoteEdit) -> Self {
        let replacements = edit.patch.replacements().iter();
        Self {
            path: edit.path.clone(),
            before: hash(&edit.text),
            after: hash(&edit.patch.apply(&edit.text)),
            replacements: replacements
                .map(|replacement| JournalReplacement {
                    start: replacement.range.start,
                    end: replacement.range.end,
                    text: replacement.text.clone(),
                })
                .collect(),
        }
    }

    fn write(&self, vault: &Vault) -> Result<(), FailedEditReason> {
        let note = vault.read(&self.path)?;
        let current = hash(&note.text);
        if current == self.after {
            return Ok(());
        }
        let replacements = self.replacements.iter().map(|replacement| Replacement {
            range: replacement.start..replacement.end,
            text: replacement.text.clone(),
        });
        let patch = Patch::new(replacements).filter(|_| current == self.before);
        let Some(patch) = patch else {
            return Err(FailedEditReason::Changed);
        };
        vault.edit(&self.path, note.revision, &patch.apply(&note.text))?;
        Ok(())
    }
}

/// Of the text and not of the file, so that the encoding of the file does not count.
fn hash(text: &str) -> String {
    Revision::of(text.as_bytes()).to_string()
}

/// Runs `work` for every item on a few threads and keeps the order.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return done;
            };
            done.push((index, work(item)));
        }
    };
    let mut done = thread::scope(|scope| {
        let threads = items.len().min(MOST_THREADS);
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(run)).collect();
        let mut done = run();
        for other in others {
            match other.join() {
                Ok(results) => done.extend(results),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// A file of bookmarks that cannot be read does not stop a rename.
fn follow_bookmarks(vault: &Vault, files: &Move) {
    if let Err(error) = Bookmarks::rename(vault, &files.from, &files.to) {
        log::warn!("the bookmarks keep the old path {}: {error}", files.from);
    }
}
