//! Tells a note that moved out of sync from one that was deleted and has a copy there.
//!
//! Erasing versions has no way back, so whatever is not known for sure counts as deleted.

use rustc_hash::{FxHashMap, FxHashSet};
use sync::{ContentHash, SyncPath, SyncPreferences};
use vault::{Entry, VaultPath};

use crate::{
    Engine,
    error::Result,
    likeness::name,
    local::{Local, Place},
    store::{Mark, Store},
};

const FACT: &str = "unsynced";
/// Enough of the hash of a path to tell it from the others.
const KEY: usize = 16;

/// The files out of sync that no missing note can have moved to.
pub(crate) struct Unsynced {
    /// `None` as long as nobody looked.
    known: Option<FxHashSet<String>>,
    is_outdated: bool,
}

fn key(place: &VaultPath) -> String {
    let mut key = ContentHash::of(place.as_str().as_bytes()).to_string();
    key.truncate(KEY);
    key
}

/// Stands for the rules that keep the files out of sync.
fn mark(preferences: &SyncPreferences) -> String {
    ContentHash::of(format!("{preferences:?}").as_bytes()).to_string()
}

impl Unsynced {
    /// What an earlier run saved.
    pub fn saved_in(store: &Store, preferences: &SyncPreferences) -> Result<Self> {
        let saved = store.fact(FACT)?;
        let known = saved.as_deref().and_then(|saved| {
            let mut lines = saved.lines();
            let has_same_rules = lines.next() == Some(mark(preferences).as_str());
            has_same_rules.then(|| lines.map(str::to_owned).collect())
        });
        Ok(Self {
            known,
            is_outdated: true,
        })
    }

    fn has(&self, place: &VaultPath) -> bool {
        self.known
            .as_ref()
            .is_none_or(|known| known.contains(&key(place)))
    }
}

/// The files that are in their place, by what a copy of them has too. The vault knows them, because
/// a file that somebody just moved or changed is not in the store yet.
struct Twins<'a> {
    by_name: FxHashMap<&'a str, Vec<&'a VaultPath>>,
    by_size: FxHashMap<u64, Vec<&'a VaultPath>>,
}

impl<'a> Twins<'a> {
    fn among(files: impl Iterator<Item = &'a Entry>) -> Self {
        let mut by_name: FxHashMap<_, Vec<_>> = FxHashMap::default();
        let mut by_size: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for entry in files {
            let place = entry.path();
            by_name.entry(name(place.as_str())).or_default().push(place);
            if let Some(stamp) = entry.stamp().filter(|stamp| stamp.size > 0) {
                by_size.entry(stamp.size).or_default().push(place);
            }
        }
        Self { by_name, by_size }
    }

    /// Whether a note with the name or the content of the file is still in its place.
    fn has(&self, engine: &Engine, entry: &Entry) -> bool {
        let look = |place: &VaultPath| match engine.look(place) {
            Local::File(seen) => Some(seen.hash),
            Local::Missing | Local::Blocked(_) => None,
        };
        let place = entry.path();
        let same_name = self.by_name.get(name(place.as_str()));
        let same_size = entry
            .stamp()
            .and_then(|stamp| self.by_size.get(&stamp.size));
        let mut same_name = same_name.into_iter().flatten();
        let mut same_size = same_size.into_iter().flatten();
        let content = look(place);
        same_name.any(|place| look(place).is_some())
            || same_size.any(|place| look(place).is_some_and(|hash| Some(hash) == content))
    }
}

impl Engine {
    pub(crate) fn is_unsynced(&self, place: &VaultPath) -> bool {
        place.is_followed() && !place.is_config() && self.rules.ignores_file(place.as_str())
    }

    /// Notes that files may be somewhere else than at the last look.
    pub(crate) fn outdate_unsynced(&mut self) {
        self.unsynced.is_outdated = true;
    }

    /// Looks at what is out of sync now. Files that came since the last look stay unknown only while
    /// a note that they can be is missing. Whatever came while that note was in its place is a copy,
    /// also when the note goes later.
    pub(crate) fn learn_unsynced(&mut self) -> Result<()> {
        if !self.unsynced.is_outdated {
            return Ok(());
        }
        let snapshot = self.vault.get()?.snapshot();
        let files = snapshot.entries().filter(|entry| !entry.is_folder());
        let files: Vec<_> = files
            .filter(|entry| self.is_unsynced(entry.path()))
            .collect();
        let arrived = self.arrived_among(&files)?;
        let known = files.iter().map(|entry| key(entry.path()));
        let known = known.filter(|key| !arrived.contains(key)).collect();
        self.unsynced.is_outdated = false;
        if self.unsynced.known.as_ref() != Some(&known) {
            self.unsynced.known = Some(known);
            self.save_unsynced()?;
        }
        Ok(())
    }

    /// The same after the rules changed: what they leave out from now on did not move there.
    pub(crate) fn relearn_unsynced(&mut self) -> Result<()> {
        self.unsynced.known = None;
        self.unsynced.is_outdated = true;
        self.learn_unsynced()
    }

    fn save_unsynced(&mut self) -> Result<()> {
        let mut lines: Vec<_> = self.unsynced.known.iter().flatten().cloned().collect();
        lines.sort_unstable();
        lines.insert(0, mark(&self.preferences));
        self.store.set_fact(FACT, &lines.join("\n"))
    }

    fn arrived_among(&self, files: &[&Entry]) -> Result<FxHashSet<String>> {
        let mut arrived = FxHashSet::default();
        let new: Vec<_> = files
            .iter()
            .filter(|entry| self.has_arrived(entry.path()))
            .collect();
        if new.is_empty() {
            return Ok(arrived);
        }
        let mut by_name: FxHashMap<&str, Vec<&SyncPath>> = FxHashMap::default();
        let mut by_size: FxHashMap<u64, Vec<&SyncPath>> = FxHashMap::default();
        for (path, record) in self.store.files() {
            by_name.entry(name(path.as_str())).or_default().push(path);
            if let Some(seen) = record.seen.filter(|seen| seen.size > 0) {
                by_size.entry(seen.size).or_default().push(path);
            }
        }
        let snapshot = self.vault.get()?.snapshot();
        let twins = Twins::among(snapshot.entries().filter(|entry| self.is_synced(entry)));
        for entry in new {
            let place = entry.path();
            let same_name = by_name.get(name(place.as_str()));
            let same_size = entry.stamp().and_then(|stamp| by_size.get(&stamp.size));
            let mut has_source = false;
            for path in same_name.into_iter().chain(same_size).flatten() {
                has_source |=
                    self.looks_missing(path) && !self.store.has_mark(path, Mark::Deleted)?;
            }
            if has_source && !twins.has(self, entry) {
                arrived.insert(key(place));
            }
        }
        Ok(arrived)
    }

    fn is_synced(&self, entry: &Entry) -> bool {
        let place = entry.path();
        !entry.is_folder() && place.is_followed() && !self.rules.ignores_file(place.as_str())
    }

    /// Whether the file came to where it does not sync after every synced note was last seen in its
    /// place.
    pub(crate) fn has_arrived(&self, place: &VaultPath) -> bool {
        !self.unsynced.has(place)
    }

    /// Whether somebody deleted the note in the app, also while no engine ran.
    pub(crate) fn was_deleted(&self, path: &SyncPath) -> Result<bool> {
        if self.store.has_mark(path, Mark::Deleted)? {
            return Ok(true);
        }
        let Place::At(place) = self.place(path) else {
            return Ok(false);
        };
        let trash = match self.vault.get()?.trash() {
            Ok(trash) => trash,
            Err(error) => {
                log::warn!("cannot tell whether {path:?} was deleted or moved: {error}");
                return Ok(true);
            }
        };
        let is_recent = |item: &vault::TrashedItem| {
            self.unheard_since
                .is_none_or(|unheard_since| item.deleted >= unheard_since)
        };
        Ok(trash
            .iter()
            .any(|item| place.is_within(&item.path) && is_recent(item)))
    }
}
