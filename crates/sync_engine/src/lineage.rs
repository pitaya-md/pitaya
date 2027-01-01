//! Finds out whether the file on the server still is the text that people shared live.

use std::{cmp::Reverse, collections::BTreeMap, ops::Bound};

use merge::{LastWord, common_start, continues, words};
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{ContentHash, SyncPath, wire::RemoteFile};
use sync_client::Error as ServerError;
use vault::VaultPath;

use crate::{Engine, erase::is_live, error::Result, live::Live, store::FileRecord};

/// How many of the newest versions can be the one that has the shared text.
const VERSIONS: usize = 30;
const PIECE: usize = 8;

/// What the versions of a file had of a text that several people shared.
pub(crate) enum Sent {
    Whole,
    /// The lines of these versions.
    Lines(FxHashSet<Vec<u8>>),
}

impl Default for Sent {
    fn default() -> Self {
        Self::Lines(FxHashSet::default())
    }
}

/// The lines that the version last agreed with the server had, the file on the server still has, and
/// the shared text lacks, with the number of copies.
#[derive(Default)]
pub(crate) struct Missing {
    /// Every version since then had them, so they were deleted from the shared text.
    deleted: FxHashMap<Vec<u8>, usize>,
    /// A version since then lacked them, or nobody can tell. Someone may have put them back.
    put_back: FxHashSet<Vec<u8>>,
}

/// All pieces of a text with a fixed length, and how often each one is there.
pub(crate) struct Pieces {
    counts: FxHashMap<Vec<u8>, usize>,
    total: usize,
}

impl Pieces {
    pub(crate) fn of(text: &[u8]) -> Self {
        let mut counts = FxHashMap::default();
        let length = PIECE.min(text.len()).max(1);
        for piece in text.windows(length) {
            *counts.entry(piece.to_vec()).or_default() += 1;
        }
        let total = counts.values().sum();
        Self { counts, total }
    }

    pub(crate) fn shared_with(&self, other: &Self) -> usize {
        let there = |piece| other.counts.get(piece).copied().unwrap_or_default();
        (self.counts.iter())
            .map(|(piece, count)| there(piece).min(*count))
            .sum()
    }
}

impl Missing {
    fn take_put_back(&mut self, is_put_back: impl Fn(&[u8], usize) -> bool) {
        let put_back = self
            .deleted
            .extract_if(|line, gone| is_put_back(line, *gone));
        self.put_back.extend(put_back.map(|(line, _)| line));
    }
}

/// Whether two texts have so much in common that they are of one note.
fn is_same_note(one: &[u8], other: &[u8]) -> bool {
    let (one, other) = (Pieces::of(one), Pieces::of(other));
    one.shared_with(&other) * 2 >= one.total.min(other.total)
}

/// The lines that say something, without the spaces at their end. Others, such as the fence of a code
/// block, are the same all over a note.
pub(crate) fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let has_word =
        |line: &&[u8]| (line.iter()).any(|byte| byte.is_ascii_alphanumeric() || !byte.is_ascii());
    text.split(|byte| *byte == b'\n')
        .map(<[u8]>::trim_ascii_end)
        .filter(has_word)
}

fn copies(text: &[u8]) -> FxHashMap<&[u8], usize> {
    let mut copies = FxHashMap::default();
    for line in lines(text) {
        *copies.entry(line).or_default() += 1;
    }
    copies
}

impl Engine {
    /// Whether someone changed the file on the server without the people who share it live. `shared`
    /// is the text that they had. If so, the next comparison starts from what the changed file has
    /// of it, so only what was changed after that counts as a change.
    pub fn has_left_shared(&mut self, path: &SyncPath, shared: &str) -> Result<bool> {
        let path = &self.live_name(path);
        let Some(there) = self.info(path)?.filter(is_live) else {
            return Ok(false);
        };
        let shared = shared.as_bytes();
        let known = self.store.file(path).cloned().unwrap_or_default();
        let is_known = known.version == Some(there.version) && known.ancestor == there.checksum;
        if is_known || there.checksum == Some(ContentHash::of(shared)) {
            return Ok(false);
        }
        let changed = self.files.download(path, Some(there.version))?.bytes;
        let Some(start) = self.shared_start(path, shared, &changed, there.version)? else {
            return Ok(true);
        };
        if start == changed {
            return Ok(false);
        }
        self.start_from(path, &start, there.version)?;
        Ok(true)
    }

    /// Whether the file that this computer and the server have came after `shared`, which nobody
    /// shares any more. Otherwise the shared text can have words that never got into a file.
    pub fn is_file_newer_than_shared(&mut self, path: &SyncPath, shared: &str) -> Result<bool> {
        let path = &self.live_name(path);
        let Some(version) = self.store.file(path).and_then(|record| record.version) else {
            return Ok(false);
        };
        let Some(file) = self.ancestor(path)? else {
            return Ok(false);
        };
        let sent = self.sent(path, shared.as_bytes(), &file, None, version)?;
        Ok(matches!(sent, Sent::Whole))
    }

    /// What `changed`, which the server has, still holds of the shared text. `None` when that is
    /// another note.
    fn shared_start(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &[u8],
        newest: u64,
    ) -> Result<Option<Vec<u8>>> {
        if !is_same_note(shared, changed) {
            return Ok(None);
        }
        let missing = self.missing(path, shared, changed, newest)?;
        // The shared text has nothing new, and lacks what someone deleted since.
        if missing.put_back.is_empty()
            && !missing.deleted.is_empty()
            && let Some(agreed) = self.ancestor(path)?
            && continues(&agreed, shared)
        {
            return Ok(Some(agreed));
        }
        let known = self.store.file(path).and_then(|record| record.version);
        Ok(Some(
            match self.sent(path, shared, changed, known, newest)? {
                Sent::Whole => shared.to_vec(),
                Sent::Lines(sent) => self.start_of(path, shared, changed, &sent, &missing),
            },
        ))
    }

    /// Lets the comparison of a note start from the text that others had as well, when they went on
    /// after this computer lost them and the app closed. What this device last agreed on with the
    /// server is older.
    pub(crate) fn start_from_shared(&mut self, path: &SyncPath, there: &RemoteFile) -> Result<()> {
        if self.live.contains_key(path) {
            return Ok(());
        }
        let held = self.held_texts.remove(path).unwrap_or_default();
        let known = self.store.file(path).and_then(|record| record.version);
        if known.is_none() || known >= Some(there.version) {
            return Ok(());
        }
        // The file continues this text, and has all of it.
        if let Some(content) = there.checksum.filter(|content| held.contains(content))
            && self.store.adopted(path)?.is_none()
        {
            self.settle(path, content, there.version)?;
            return self.store.forget_shared(path);
        }
        let Some(content) = self.store.shared(path) else {
            return Ok(());
        };
        let is_owed = self.store.adopted(path)? == Some(there.version);
        if let Some(shared) = self.start(content).filter(|_| !is_owed) {
            let changed = self.files.download(path, Some(there.version))?.bytes;
            if let Some(start) = self.shared_start(path, &shared, &changed, there.version)? {
                self.start_from(path, &start, there.version)?;
            }
        }
        self.store.forget_shared(path)
    }

    /// Tells sync that the text of the others takes the place of the file, which they may not have
    /// yet. The file then counts as a change of the text that both started from.
    pub fn adopt_shared(&mut self, path: &SyncPath, shared: &str) -> Result<()> {
        let path = &self.live_name(path);
        let Some(version) = self.store.file(path).and_then(|record| record.version) else {
            return Ok(());
        };
        let Some(file) = self.ancestor(path)? else {
            return Ok(());
        };
        let sent = self.sent_lines(path, shared.as_bytes(), &file, None, version);
        let start = self.start_of(path, shared.as_bytes(), &file, &sent, &Missing::default());
        if start != file {
            // Nobody may have merged the one before, when the shared text comes a second time.
            let version = self.store.adopted(path)?.unwrap_or(version);
            self.store.mark_adopted(path, version)?;
            self.start_from(path, &start, version)?;
            self.hear_words(path, shared.as_bytes());
        }
        Ok(())
    }

    /// Lets the next comparison start from a text that the server may not have.
    pub(crate) fn start_from(&mut self, path: &SyncPath, start: &[u8], newest: u64) -> Result<()> {
        let ancestor = ContentHash::of(start);
        let known = self.store.file(path);
        let record = FileRecord {
            version: Some(newest.saturating_sub(1)),
            ancestor: Some(ancestor),
            seen: known.and_then(|record| record.seen),
            conflict: known.and_then(|record| record.conflict),
            ..FileRecord::default()
        };
        self.store.set_file(path, record)?;
        self.guessed_starts.insert(path.clone(), newest);
        self.seal_start(ancestor, start)
    }

    /// What a shared text and the file on the server started from. Words that the shared text had
    /// while this computer was there are not new in the file.
    /// A line that was sent and is not in the file any more was deleted there.
    pub(crate) fn start_of(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &[u8],
        sent: &FxHashSet<Vec<u8>>,
        missing: &Missing,
    ) -> Vec<u8> {
        let had = self.live_words.get(path);
        let is_old = |word: &[u8]| {
            had.is_some_and(|had| {
                let next = had.range::<[u8], _>((Bound::Included(word), Bound::Unbounded));
                next.take(1).any(|other| other.starts_with(word))
            })
        };
        let there: FxHashSet<_> = lines(changed).collect();
        let written_again = self.written_again(path, shared, changed);
        let is_known = |line: &[u8]| {
            let line = line.trim_ascii_end();
            sent.contains(line) && !there.contains(line) && !written_again.contains(line)
        };
        let mut deleted = self.deleted_lines(path, shared, changed, missing);
        let was_shared = |line: &[u8]| {
            let line = line.trim_ascii_end();
            if let Some(copies) = deleted.get_mut(line).filter(|copies| **copies > 0) {
                *copies -= 1;
                return Some(true);
            }
            missing.put_back.contains(line).then_some(false)
        };
        common_start(
            shared,
            changed,
            LastWord::Unfinished,
            is_old,
            is_known,
            was_shared,
        )
    }

    /// The lines of `changed` that the shared text lost, here or while this computer was away,
    /// and how many copies of each one. A copy more than the shared text ever had is a new one.
    fn deleted_lines<'a>(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &'a [u8],
        missing: &Missing,
    ) -> FxHashMap<&'a [u8], usize> {
        let missed = self.missed_lines.get(path);
        let mut deleted = FxHashMap::default();
        for line in lines(changed) {
            let most = missed.and_then(|missed| missed.get(line)).copied();
            let most = most.unwrap_or_default();
            let copies = deleted.entry(line).or_insert(0);
            *copies = (*copies + 1).min(most);
        }
        for line in lines(shared) {
            if let Some(copies) = deleted.get_mut(line) {
                *copies = copies.saturating_sub(1);
            }
        }
        for (line, copies) in &mut deleted {
            *copies = (*copies).max(missing.deleted.get(*line).copied().unwrap_or_default());
            if missing.put_back.contains(*line) {
                *copies = 0;
            }
        }
        deleted
    }

    /// Compares the shared text with the version last agreed with the server. Without that version,
    /// or with a guess in its place, nothing counts as missing.
    pub(crate) fn missing(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &[u8],
        newest: u64,
    ) -> Result<Missing> {
        let mut missing = Missing::default();
        let known = self.store.file(path).and_then(|record| record.version);
        let (Some(known), Some(agreed)) = (known, self.ancestor(path)?) else {
            return Ok(missing);
        };
        let (here, there) = (copies(shared), copies(changed));
        let of = |copies: &FxHashMap<&[u8], usize>, line: &[u8]| {
            copies.get(line).copied().unwrap_or_default()
        };
        for (line, count) in copies(&agreed) {
            let gone = count.min(of(&there, line)).saturating_sub(of(&here, line));
            if gone > 0 {
                missing.deleted.insert(line.to_vec(), gone);
            }
        }
        if missing.deleted.is_empty() {
            return Ok(missing);
        }
        let agreed = Some(ContentHash::of(&agreed));
        let mut versions = self.files.history(path)?;
        if !(versions.iter()).any(|version| version.version == known && version.checksum == agreed)
        {
            return Ok(Missing::default());
        }
        versions.retain(|version| version.version > known && version.version < newest);
        let are_all_read = versions.len() <= VERSIONS;
        for version in versions.into_iter().take(VERSIONS) {
            let content = match self.files.download(path, Some(version.version)) {
                Err(ServerError::NotFound) => Vec::new(),
                content => content?.bytes,
            };
            let had = copies(&content);
            missing.take_put_back(|line, gone| of(&had, line) < of(&here, line) + gone);
        }
        if !are_all_read {
            missing.take_put_back(|_, _| true);
        }
        Ok(missing)
    }

    /// Tells sync which lines the shared text of a note had while this computer was away from the
    /// others, and the most copies of each one that it had at once. A line that the server has and
    /// the shared text lost was deleted, and is nothing new.
    pub fn hear_missed(&mut self, path: &SyncPath, missed: &BTreeMap<String, usize>) {
        let path = self.live_name(path);
        self.room_texts.remove(&path);
        let known = self.missed_lines.entry(path).or_default();
        for (text, copies) in missed {
            for line in lines(text.as_bytes()) {
                let most = known.entry(line.to_vec()).or_default();
                *most = (*most).max(*copies);
            }
        }
    }

    /// Tells sync which texts a shared note had here, oldest first, before its sharing ends. The
    /// file continues each of them, so a version on the server that is one of them has no news.
    pub fn hear_held(&mut self, path: &SyncPath, texts: Vec<ContentHash>) {
        let path = self.live_name(path);
        self.held_texts.insert(path, texts);
    }

    pub(crate) fn forget_heard(&mut self, path: &SyncPath) {
        self.live_words.remove(path);
        self.missed_lines.remove(path);
    }

    /// Keeps in mind what the file of a shared note has. Without the others, and until the file
    /// follows the text that took its place, it can have words that are new to them.
    pub(crate) fn hear_file(&mut self, path: &SyncPath, place: &VaultPath) -> Result<()> {
        let Some(live) = self.live.get(path) else {
            return Ok(());
        };
        let is_shared = !matches!(live, Live::Waiting);
        if let Ok(text) = self.vault.read_bytes(place) {
            self.hear_absences(path, &text.bytes);
            if !is_shared {
                return Ok(());
            }
            self.hear_room(path, &text.bytes);
            if self.store.adopted(path)?.is_none() {
                self.hear_words(path, &text.bytes);
                self.remember_shared(path, &text.bytes)?;
            }
        }
        Ok(())
    }

    /// The app can be closed at any moment, without a word to the others or to sync.
    fn remember_shared(&mut self, path: &SyncPath, text: &[u8]) -> Result<()> {
        let content = ContentHash::of(text);
        let before = self.store.shared(path);
        if before == Some(content) {
            return Ok(());
        }
        self.store.set_shared(path, content)?;
        self.seal_start(content, text)?;
        match before {
            Some(_) => self.release_starts(None),
            None => Ok(()),
        }
    }

    /// Keeps in mind what a shared text had.
    pub(crate) fn hear_words(&mut self, path: &SyncPath, shared: &[u8]) {
        let had = self.live_words.entry(path.clone()).or_default();
        had.extend(words(shared).map(<[u8]>::to_vec));
    }

    /// What the versions since the `known` one have of a shared text. With all of it, the file on
    /// the server came after that.
    pub(crate) fn sent(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &[u8],
        known: Option<u64>,
        newest: u64,
    ) -> Result<Sent> {
        if continues(changed, shared) {
            return Ok(Sent::Whole);
        }
        let mut versions = self.files.history(path)?;
        versions.retain(|version| version.version < newest && Some(version.version) >= known);
        versions.sort_by_key(|version| Reverse(version.version));
        let hash = ContentHash::of(shared);
        if versions
            .iter()
            .any(|version| version.checksum == Some(hash))
        {
            return Ok(Sent::Whole);
        }
        let mut sent = FxHashSet::default();
        for version in versions.into_iter().take(VERSIONS) {
            let content = match self.files.download(path, Some(version.version)) {
                // A cleanup of the server took it, so its lines do not count as sent.
                Err(ServerError::NotFound) => continue,
                content => content?,
            };
            if continues(&content.bytes, shared) {
                return Ok(Sent::Whole);
            }
            sent.extend(lines(&content.bytes).map(<[u8]>::to_vec));
            // What was gone before the shared text had this can have been written in it again.
            if continues(shared, &content.bytes) {
                break;
            }
        }
        Ok(Sent::Lines(sent))
    }

    /// The lines of [`Engine::sent`]. Without an answer of the server no line counts as sent.
    pub(crate) fn sent_lines(
        &self,
        path: &SyncPath,
        shared: &[u8],
        changed: &[u8],
        known: Option<u64>,
        newest: u64,
    ) -> FxHashSet<Vec<u8>> {
        match self.sent(path, shared, changed, known, newest) {
            Ok(Sent::Lines(sent)) => sent,
            Ok(Sent::Whole) => FxHashSet::default(),
            Err(error) => {
                log::warn!("{path:?} is not compared with its versions: {error}");
                FxHashSet::default()
            }
        }
    }
}
