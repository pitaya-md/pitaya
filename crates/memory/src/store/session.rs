use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use vault::{CacheLock, Error, FileName, Revision, StatePath, Vault, VaultPath};

use super::{
    Action, Change, ChangeId, MAX_WRITES_PER_MINUTE, NoteChange, Result, Settings, StoreError,
    Suggestion, SuggestionId, Written,
    change::{ChangeRecord, SuggestionRecord},
    text::{carry_state, text_of},
};
use crate::{Access, AgentName, MemoryId, MemoryNote, NotAMemory};

const CHANGES: &str = "memory/changes";
const SUGGESTIONS: &str = "memory/suggestions";
const OLD_CHANGES_PER_WRITE: usize = 32;
const INTERRUPTED: &str = "cache/memory/writing.json";

/// The turn of one call to work on the memories, across all processes. Starts by repairing what a
/// crashed one left.
pub(super) struct Session<'a> {
    pub vault: &'a Vault,
    pub folder: VaultPath,
    _lock: CacheLock,
}

/// A file in the memory folder that can be read as a memory.
#[derive(Clone)]
pub(super) struct MemoryFile {
    pub path: VaultPath,
    pub file: String,
    pub note: MemoryNote,
}

impl MemoryFile {
    pub fn changed_to(self, after: String) -> NoteChange {
        NoteChange {
            memory: Some(self.note.id),
            path: self.path,
            before: Some(self.file),
            after: Some(after),
        }
    }
}

/// The parts of a write, in an order in which the process may die after any of them.
#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    /// Names the change that is about to happen, on this device only.
    Announce,
    /// Adds the change file.
    Record,
    /// Writes the note that decides whether the change happened.
    WriteNote,
    /// Writes one of the notes that follow from it.
    WriteOther(usize),
    /// Removes the suggestion that the change answers, and forgets the announcement.
    Finish,
}

#[derive(Serialize, Deserialize)]
struct Interrupted {
    change: String,
}

impl<'a> Session<'a> {
    /// The lock is a file, so the switch is read before it is taken, and again after the wait.
    pub fn begin(vault: &'a Vault) -> Result<Self> {
        let settings = || {
            let settings = Settings::read(vault.location())?;
            settings.is_on().then_some(settings).ok_or(StoreError::Off)
        };
        settings()?;
        let lock = Self::lock(vault)?;
        let session = Self {
            vault,
            folder: settings()?.memory_folder().clone(),
            _lock: lock,
        };
        session.repair()?;
        Ok(session)
    }

    pub fn begin_for_agent(vault: &'a Vault, access: &Access) -> Result<Self> {
        let session = Self::begin(vault)?;
        if Settings::read(vault.location())?.access(access.agent())? != *access {
            return Err(StoreError::StaleAccess);
        }
        session.check_rate(&access.author())?;
        Ok(session)
    }

    /// Repairs an interrupted write after the feature was turned off.
    pub fn finish_interrupted(vault: &'a Vault, folder: VaultPath) -> Result<()> {
        if !vault
            .location()
            .join(interrupted()?.as_vault_path().as_str())
            .exists()
        {
            return Ok(());
        }
        let session = Self {
            vault,
            folder,
            _lock: Self::lock(vault)?,
        };
        session.repair()?;
        Ok(())
    }

    pub fn lock(vault: &Vault) -> Result<CacheLock> {
        Ok(vault.lock_cache(&Self::cache_name()?)?)
    }

    pub fn cache_name() -> Result<FileName> {
        Ok(FileName::parse("memory")?)
    }

    /// Learns what others did in the memory folder.
    pub fn refresh(&self) -> Result<()> {
        Ok(self.vault.refresh(&self.folder)?)
    }

    pub fn memories(&self) -> Result<Vec<MemoryFile>> {
        self.refresh()?;
        let folder = &self.folder;
        let snapshot = self.vault.snapshot();
        let Some(folder) = snapshot.entry(folder) else {
            return Ok(Vec::new());
        };
        let mut memories = Vec::new();
        for entry in folder.descendants() {
            if entry.is_folder() || !entry.path().is_markdown() {
                continue;
            }
            let file = match self.read(entry.path()) {
                Ok(Some(file)) => file,
                Ok(None) => continue,
                Err(error) => {
                    log::warn!("skipped a note in the memory folder: {error}");
                    continue;
                }
            };
            if let Ok(note) = MemoryNote::read(text_of(&file)) {
                memories.push(MemoryFile {
                    path: entry.path().clone(),
                    file,
                    note,
                });
            }
        }
        Ok(memories)
    }

    /// The whole file. Nothing when there is none, or none that holds text.
    pub fn read(&self, path: &VaultPath) -> Result<Option<String>> {
        match self.vault.read_bytes(path) {
            Ok(blob) => Ok(String::from_utf8(blob.bytes).ok()),
            Err(Error::NotFound(_) | Error::IsFolder(_) | Error::Symlink(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The note of a change as it is now, also when a person renamed it.
    pub fn find(&self, note: &NoteChange) -> Result<Option<(VaultPath, String)>> {
        self.find_among(note, &mut None)
    }

    /// Like [`Session::find`] for many notes, which reads the memories once at most.
    pub fn find_among(
        &self,
        note: &NoteChange,
        memories: &mut Option<Vec<MemoryFile>>,
    ) -> Result<Option<(VaultPath, String)>> {
        let file = self.read(&note.path)?;
        let Some(id) = note.memory else {
            return match (file, &note.after) {
                (Some(file), _) => Ok(Some((note.path.clone(), file))),
                (None, Some(after)) => self.find_text(after),
                (None, None) => Ok(None),
            };
        };
        if let Some(file) = file
            && memory_of(&file).is_none_or(|other| other == id)
        {
            return Ok(Some((note.path.clone(), file)));
        }
        let known = match memories {
            Some(known) => known,
            None => memories.insert(self.memories()?),
        };
        let renamed = known.iter().find(|memory| memory.note.id == id);
        Ok(renamed.map(|memory| (memory.path.clone(), memory.file.clone())))
    }

    /// The note that decides whether a change happened. A new note without an id is looked for only at
    /// its path, because another one may have the same text.
    fn main_file(&self, change: &Change) -> Result<Option<String>> {
        let note = &change.note;
        if note.memory.is_none() && note.before.is_none() {
            return self.read(&note.path);
        }
        Ok(self.find(note)?.map(|(_, file)| file))
    }

    /// The note with exactly this text, when there is only one.
    fn find_text(&self, text: &str) -> Result<Option<(VaultPath, String)>> {
        let snapshot = self.vault.snapshot();
        let mut found = None;
        for entry in snapshot.entries() {
            let has_its_size = entry
                .stamp()
                .is_some_and(|stamp| usize::try_from(stamp.size) == Ok(text.len()));
            if has_its_size
                && entry.path().is_markdown()
                && let Some(file) = self.read(entry.path())?
                && file == text
                && found.replace((entry.path().clone(), file)).is_some()
            {
                return Ok(None);
            }
        }
        Ok(found)
    }

    /// Needs a folder that was just refreshed.
    pub fn free_path(&self, name: &FileName) -> VaultPath {
        let path = self.folder.join(name);
        self.vault.snapshot().available_path(&path)
    }

    /// A link that leads to this note only.
    pub fn link(&self, path: &VaultPath) -> String {
        let name_of = |path: &VaultPath| path.split_extension().0.to_lowercase();
        let name = name_of(path);
        let snapshot = self.vault.snapshot();
        let namesakes = snapshot
            .entries()
            .filter(|entry| entry.path().is_markdown() && name_of(entry.path()) == name)
            .count();
        let target = if namesakes > 1 {
            path.as_str().rsplit_once('.').map_or("", |(path, _)| path)
        } else {
            path.split_extension().0
        };
        format!("[[{target}]]")
    }

    /// Makes a change happen, or leaves no trace of it.
    pub fn write(&self, memory: MemoryId, change: Change) -> Result<Written> {
        self.commit(&change)?;
        let Change { id, note, .. } = change;
        Ok(Written {
            change: id,
            memory,
            path: note.path,
            revision: Revision::of(note.after.unwrap_or_default().as_bytes()),
        })
    }

    pub fn commit(&self, change: &Change) -> Result<()> {
        self.make_happen(change)?;
        if let Err(error) = self.remove_old_changes(change.id) {
            log::warn!("could not remove old changes: {error}");
        }
        Ok(())
    }

    fn make_happen(&self, change: &Change) -> Result<()> {
        if let Some(note) = change
            .notes()
            .find(|note| !self.vault.may_write(&note.path))
        {
            return Err(Error::ReadOnly(note.path.clone()).into());
        }
        let Err(error) = steps(change).try_for_each(|step| self.run(change, step)) else {
            return Ok(());
        };
        if self.main_file(change)? == change.note.after {
            self.repair()?;
            return Ok(());
        }
        self.vault.remove_state(&change_path(change.id)?)?;
        self.vault.remove_state(&interrupted()?)?;
        Err(error)
    }

    pub fn run(&self, change: &Change, step: Step) -> Result<()> {
        match step {
            Step::Announce => {
                let change = change.id.to_string();
                self.create_state(&interrupted()?, &Interrupted { change })
            }
            Step::Record => {
                self.create_state(&change_path(change.id)?, &ChangeRecord::from(change))
            }
            Step::WriteNote => self.write_note(&change.note),
            Step::WriteOther(index) => match change.others.get(index) {
                Some(note) => self.follow(note),
                None => Ok(()),
            },
            Step::Finish => self.finish(change),
        }
    }

    fn finish(&self, change: &Change) -> Result<()> {
        if let Action::AcceptSuggestion(suggestion) = change.action {
            self.remove_suggestion(suggestion)?;
        }
        Ok(self.vault.remove_state(&interrupted()?)?)
    }

    fn write_note(&self, note: &NoteChange) -> Result<()> {
        let path = &note.path;
        match (&note.before, &note.after) {
            (None, Some(after)) => {
                self.vault.create(path, after)?;
            }
            (Some(before), Some(after)) => {
                let base = Revision::of(before.as_bytes());
                self.vault.replace(path, base, after.as_bytes())?;
            }
            (Some(before), None) => {
                let expected = Revision::of(before.as_bytes());
                let current = self.vault.read_bytes(path)?.revision;
                if current != expected {
                    return Err(StoreError::Vault(Error::Conflict {
                        path: path.clone(),
                        expected,
                        current,
                    }));
                }
                self.vault.delete(path)?;
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// Brings a note in line with a change that has happened. When the person has edited the note
    /// since, only its status and review state change.
    fn follow(&self, note: &NoteChange) -> Result<()> {
        let (Some(before), Some(after)) = (&note.before, &note.after) else {
            return Ok(());
        };
        loop {
            let Some((path, file)) = self.find(note)? else {
                return Ok(());
            };
            let target = if file == *after || file == *before {
                after.clone()
            } else {
                match carry_state(before, after, &file) {
                    Ok(target) => target,
                    Err(StoreError::Properties(error)) => {
                        log::warn!("{path} keeps its status: {error}");
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                }
            };
            let base = Revision::of(file.as_bytes());
            match self.vault.replace(&path, base, target.as_bytes()) {
                Err(Error::Conflict { .. } | Error::NotFound(_)) => {}
                // It became so after the change began. Nothing can finish it any more.
                Err(error @ Error::ReadOnly(_)) => {
                    log::warn!("a change left out a note: {error}");
                    return Ok(());
                }
                written => {
                    written?;
                    return Ok(());
                }
            }
        }
    }

    /// Completes or removes the change that a crash interrupted.
    fn repair(&self) -> Result<()> {
        let marker = interrupted()?;
        let id = match self.vault.read_state::<Interrupted>(&marker) {
            Ok(None) => return Ok(()),
            Ok(Some(interrupted)) => ChangeId::parse(&interrupted.change),
            Err(error @ Error::InvalidState { .. }) => {
                log::warn!("ignored a damaged marker: {error}");
                None
            }
            Err(error) => return Err(error.into()),
        };
        if let Some(id) = id
            && let Some(change) = self.change(id)?
        {
            if self.has_happened(&change)? {
                for note in &change.others {
                    self.follow(note)?;
                }
                return self.finish(&change);
            }
            self.vault.remove_state(&change_path(id)?)?;
        }
        self.vault.remove_state(&marker)?;
        Ok(())
    }

    /// An edit by the person hides whether the agent's text was there first. The change is then kept,
    /// because a change that is listed for nothing is better than one that is missing.
    fn has_happened(&self, change: &Change) -> Result<bool> {
        let note = &change.note;
        let file = self.main_file(change)?;
        Ok(match (&note.before, &note.after, file) {
            (None, Some(_), Some(file)) => memory_of(&file) == note.memory,
            (None, _, _) => false,
            (Some(_), None, file) => file.is_none(),
            (Some(before), Some(_), file) => file.as_ref() != Some(before),
        })
    }

    fn create_state(&self, path: &StatePath, value: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(value)?;
        self.vault.create(path.as_vault_path(), bytes)?;
        Ok(())
    }

    /// Nothing when there is no such change, or none that this version can read.
    pub fn change(&self, id: ChangeId) -> Result<Option<Change>> {
        let record = self.read_record::<ChangeRecord>(&change_path(id)?)?;
        Ok(record
            .and_then(ChangeRecord::into_change)
            .filter(|change| change.id == id))
    }

    /// Removes changes that are too old to undo and have nothing left to review. Looks at a few of
    /// them, from another place each time, so that unreviewed ones do not hide the others.
    fn remove_old_changes(&self, latest: ChangeId) -> Result<()> {
        let mut old = self.change_ids()?;
        old.retain(|id| id.is_old());
        let start = latest.random_index(old.len());
        old.rotate_left(start);
        let mut memories = None;
        for id in old.into_iter().take(OLD_CHANGES_PER_WRITE) {
            let Some(change) = self.change(id)? else {
                continue;
            };
            if !self.waits_for_review(&change, &mut memories)? {
                self.vault.remove_state(&change_path(id)?)?;
            }
        }
        Ok(())
    }

    /// `memories` is read at most once, for a memory that is not where the change left it.
    fn waits_for_review(
        &self,
        change: &Change,
        memories: &mut Option<Vec<MemoryFile>>,
    ) -> Result<bool> {
        for note in change.notes() {
            let Some(id) = note.memory else {
                continue;
            };
            let file = self.read(&note.path)?;
            let here = match file.as_deref().map(text_of).map(MemoryNote::read) {
                Some(Err(NotAMemory::Unreadable)) => return Ok(true),
                Some(Ok(memory)) if memory.id == id => Some(memory),
                Some(Ok(_) | Err(NotAMemory::Property(_))) | None => None,
            };
            let is_unreviewed = match here {
                Some(memory) => !memory.is_reviewed,
                None => {
                    let memories = match memories {
                        Some(memories) => memories,
                        None => memories.insert(self.memories()?),
                    };
                    memories
                        .iter()
                        .any(|memory| memory.note.id == id && !memory.note.is_reviewed)
                }
            };
            if is_unreviewed {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn suggestion(&self, id: SuggestionId) -> Result<Option<Suggestion>> {
        let record = self.read_record::<SuggestionRecord>(&suggestion_path(id)?)?;
        Ok(record
            .and_then(SuggestionRecord::into_suggestion)
            .filter(|suggestion| suggestion.id == id))
    }

    fn read_record<T: serde::de::DeserializeOwned>(&self, path: &StatePath) -> Result<Option<T>> {
        match self.vault.read_state(path) {
            Err(Error::InvalidState { path, .. }) => {
                log::warn!("ignored {path}, which cannot be read");
                Ok(None)
            }
            record => Ok(record?),
        }
    }

    pub fn change_ids(&self) -> Result<Vec<ChangeId>> {
        self.ids(CHANGES, ChangeId::parse)
    }

    pub fn suggestion_ids(&self) -> Result<Vec<SuggestionId>> {
        self.ids(SUGGESTIONS, SuggestionId::parse)
    }

    fn ids<T: Ord>(&self, folder: &str, parse: fn(&str) -> Option<T>) -> Result<Vec<T>> {
        let example = StatePath::parse(&format!("{folder}/x.json"))?;
        let folder = example.as_vault_path().parent();
        let files = self
            .vault
            .state_files(&folder.unwrap_or_else(VaultPath::root))?;
        let mut ids: Vec<_> = files
            .iter()
            .filter_map(|file| parse(file.as_vault_path().split_extension().0))
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    pub fn add_suggestion(&self, suggestion: &Suggestion) -> Result<()> {
        self.create_state(
            &suggestion_path(suggestion.id)?,
            &SuggestionRecord::from(suggestion),
        )
    }

    pub fn remove_suggestion(&self, id: SuggestionId) -> Result<()> {
        Ok(self.vault.remove_state(&suggestion_path(id)?)?)
    }

    /// The files of the last minute say how often an agent wrote, in every process.
    fn check_rate(&self, agent: &AgentName) -> Result<()> {
        let now = Timestamp::now();
        let is_recent = |time: Option<Timestamp>| {
            let age = time.map(|time| now.duration_since(time));
            age.is_some_and(|age| !age.is_negative() && age < SignedDuration::from_mins(1))
        };
        let mut writes = 0;
        for id in self.change_ids()? {
            if is_recent(id.time())
                && let Some(change) = self.change(id)?
                && change.agent.as_ref() == Some(agent)
            {
                writes += 1;
            }
        }
        for id in self.suggestion_ids()? {
            if is_recent(id.time())
                && let Some(suggestion) = self.suggestion(id)?
                && suggestion.agent == *agent
            {
                writes += 1;
            }
        }
        if writes >= MAX_WRITES_PER_MINUTE {
            return Err(StoreError::TooManyWrites);
        }
        Ok(())
    }
}

pub(super) fn steps(change: &Change) -> impl Iterator<Item = Step> {
    [Step::Announce, Step::Record, Step::WriteNote]
        .into_iter()
        .chain((0..change.others.len()).map(Step::WriteOther))
        .chain([Step::Finish])
}

fn memory_of(file: &str) -> Option<MemoryId> {
    MemoryNote::read(text_of(file)).ok().map(|note| note.id)
}

fn interrupted() -> Result<StatePath> {
    Ok(StatePath::parse(INTERRUPTED)?)
}

fn change_path(id: ChangeId) -> Result<StatePath> {
    Ok(StatePath::parse(&format!("{CHANGES}/{id}.json"))?)
}

fn suggestion_path(id: SuggestionId) -> Result<StatePath> {
    Ok(StatePath::parse(&format!("{SUGGESTIONS}/{id}.json"))?)
}
