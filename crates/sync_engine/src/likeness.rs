//! Finds where a file went that somebody moved and changed while nobody watched.

use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

use merge::is_mergeable;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{Access, AccessRule, ContentHash, SyncPath};
use sync_client::Error as ServerError;
use vault::VaultPath;

use crate::{
    Engine,
    error::Result,
    local::{Local, Place, comments_of},
    store::FileRecord,
};

/// With more pairs of files than this, only files with the same name are compared.
const PAIRS: usize = 10_000;

/// The different lines of a text, without the empty ones.
pub(crate) struct Lines(FxHashSet<u64>);

impl Lines {
    fn of(content: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(content).ok()?;
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let hash = |line: &str| {
            let mut hasher = DefaultHasher::new();
            line.hash(&mut hasher);
            hasher.finish()
        };
        Some(Self(lines.map(hash).collect()))
    }

    /// How many lines of this text the other one still has, when it is at least half of them.
    fn kept_in(&self, other: &Self) -> Option<usize> {
        let kept = self.0.intersection(&other.0).count();
        (kept > 0 && kept * 2 >= self.0.len()).then_some(kept)
    }
}

pub(crate) fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn extension(path: &str) -> &str {
    name(path)
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension)
}

pub(crate) fn covers(rule: &str, path: &SyncPath) -> bool {
    if rule.ends_with('/') {
        path.as_str().starts_with(rule)
    } else {
        path.as_str() == rule
    }
}

impl Engine {
    /// The paths of the restrictions that this person knows of.
    pub(crate) fn limits(&self) -> impl Iterator<Item = &str> {
        let own = match &self.access {
            Some(Access::Limited { rules, .. }) => rules.as_slice(),
            Some(Access::Full) | None => &[],
        };
        let own = own.iter().map(|AccessRule { path, .. }| path.as_str());
        let all = self.overview.iter().flat_map(|overview| {
            let restricted = overview.rules.items.iter().filter(|rule| rule.restricted);
            restricted.map(|rule| rule.path.as_str())
        });
        own.chain(all)
    }

    /// Whether an access rule holds for `to` and not for `from`.
    fn has_own_rule(&self, from: &SyncPath, to: &SyncPath) -> bool {
        self.limits()
            .any(|rule| covers(rule, to) && !covers(rule, from))
    }

    pub(crate) fn is_restricted_itself(&self, path: &SyncPath) -> bool {
        self.limits().any(|rule| rule == path.as_str())
    }

    /// The same for a file whose restriction went along with it on the server.
    fn was_restricted_itself(&self, path: &SyncPath) -> bool {
        let origin = self.store.origins().get(path);
        self.is_restricted_itself(&self.server_path(path))
            || origin.is_some_and(|origin| origin.rule == origin.from.as_str())
    }

    /// Finds where files went that are restricted themselves, by half of their lines or else by their
    /// name alone. A wrong guess restricts a new file, which a person can see and undo. When several files can be meant, they
    /// all wait.
    pub(crate) fn find_restricted_moves(
        &mut self,
        gone: &[SyncPath],
        new: &[SyncPath],
    ) -> Result<()> {
        let mut by_name: BTreeMap<String, (Vec<SyncPath>, Vec<SyncPath>)> = BTreeMap::new();
        for from in gone {
            let is_known = self.store.file(from).is_some();
            if is_known && self.was_restricted_itself(from) && !self.was_deleted(from)? {
                let name = name(from.as_str()).to_owned();
                if let Some(to) = self.find_text(from, new)? {
                    self.move_record(from, &to)?;
                    self.note(&to, true)?;
                    continue;
                }
                by_name.entry(name).or_default().0.push(from.clone());
            }
        }
        for to in new {
            let is_here = |place| !matches!(self.look(place), Local::Missing);
            if self.store.file(to).is_none()
                && matches!(self.place(to), Place::At(place) if is_here(&place))
                && !self.is_restricted_itself(to)
                && let Some((_, targets)) = by_name.get_mut(name(to.as_str()))
            {
                targets.push(to.clone());
            }
        }
        for (gone, new) in by_name.into_values() {
            match (gone.as_slice(), new.as_slice()) {
                (_, []) => {}
                ([from], [to]) => {
                    self.move_record(from, to)?;
                    self.note(to, true)?;
                }
                _ => self.unclear.extend(gone.into_iter().chain(new)),
            }
        }
        Ok(())
    }

    /// The new file with the text of one that is gone, the one with the same name first.
    fn find_text(&mut self, from: &SyncPath, new: &[SyncPath]) -> Result<Option<SyncPath>> {
        let is_other_name = |to: &&SyncPath| name(to.as_str()) != name(from.as_str());
        let mut new: Vec<_> = new.iter().collect();
        new.sort_by_key(is_other_name);
        for to in new {
            if extension(to.as_str()) == extension(from.as_str())
                && self.store.file(to).is_none()
                && self.is_text_of(from, to)?
            {
                return Ok(Some(to.clone()));
            }
        }
        Ok(None)
    }

    /// Finds files that disappeared at one path and appeared at another with other content. The
    /// server then hears of a new name before it gets the new text, so the versions follow the note
    /// to where it is now, and nobody reads them at the old path.
    ///
    /// A file that leaves a folder with a rule of its own only counts when nothing in it changed,
    /// because its versions become visible to more people. A restricted text that is still here counts
    /// as moved even if somebody deleted the note after copying it. A restriction goes along when it is
    /// of the file itself, or of a folder that got another name.
    pub(crate) fn find_edited_moves(
        &mut self,
        gone: Vec<SyncPath>,
        new: Vec<SyncPath>,
    ) -> Result<()> {
        let is_open = |engine: &Self, path: &SyncPath| engine.store.file(path).is_none();
        let mut left = Vec::new();
        for path in gone {
            let is_certain = self.store.file(&path).map(FileRecord::is_certain);
            let is_restricted = self.is_restricted(&path)?;
            if is_certain.is_some_and(|is_certain| is_certain || is_restricted) {
                left.push((path, is_restricted));
            }
        }
        // They choose first, because a mix of two texts can be like an open note too.
        left.sort_by_key(|(_, is_restricted)| !is_restricted);
        let mut new: Vec<_> = new.into_iter().filter(|path| is_open(self, path)).collect();
        let only_same_name = left.len() * new.len() > PAIRS;
        let mut texts: FxHashMap<SyncPath, Option<Lines>> = FxHashMap::default();
        for (from, is_restricted) in left {
            let candidates: Vec<_> = new
                .iter()
                .filter(|to| {
                    let is_same_name = name(to.as_str()) == name(from.as_str());
                    extension(to.as_str()) == extension(from.as_str())
                        && (is_same_name || !only_same_name)
                        && (!self.has_own_rule(to, &from)
                            || self.was_restricted_itself(&from)
                            || self.brings_restriction(to, &self.server_path(&from)))
                })
                .cloned()
                .collect();
            if candidates.is_empty() {
                continue;
            }
            self.check_halt()?;
            self.learn_gone_text(&from)?;
            if is_restricted
                && is_mergeable(from.as_str())
                && self.gone_text(&from).is_none()
                && !self.was_deleted(&from)?
            {
                // Any of them can be the restricted note, because the server no longer has its text.
                for to in &candidates {
                    self.may_come_from(to, &from)?;
                }
                continue;
            }
            for to in &candidates {
                if !texts.contains_key(to) {
                    let content = match self.place(to) {
                        Place::At(place) => self.vault.read_bytes(&place).ok(),
                        Place::Ignored | Place::Refused(_) => None,
                    };
                    let lines = content.and_then(|content| Lines::of(&content.bytes));
                    texts.insert(to.clone(), lines);
                }
            }
            let best = candidates
                .into_iter()
                .filter_map(|to| {
                    let is_same_name = name(to.as_str()) == name(from.as_str());
                    let kept = self
                        .gone_text(&from)
                        .zip(texts.get(&to).and_then(Option::as_ref))
                        .and_then(|(old, new)| old.kept_in(new));
                    let closes = is_same_name && self.has_own_rule(&from, &to);
                    (kept.is_some() || closes).then_some((kept, is_same_name, to))
                })
                .max();
            if let Some((.., to)) = best
                && (is_restricted || !self.was_deleted(&from)?)
            {
                self.move_record(&from, &to)?;
                new.retain(|path| *path != to);
            }
        }
        Ok(())
    }

    fn gone_text(&self, path: &SyncPath) -> Option<&Lines> {
        let ancestor = self.store.file(path)?.ancestor?;
        self.gone_texts.get(&ancestor)?.as_ref()
    }

    fn learn_gone_text(&mut self, path: &SyncPath) -> Result<()> {
        let Some(ancestor) = self.store.file(path).and_then(|record| record.ancestor) else {
            return Ok(());
        };
        if self.gone_texts.contains_key(&ancestor) {
            return Ok(());
        }
        let record = self.store.file(path);
        let moved_from = record.and_then(|record| record.moved_from.as_ref());
        let mut renames = self.store.renames().iter();
        let renamed = || renames.find(|(_, from)| *from == path).map(|(to, _)| to);
        let server_path = moved_from.or_else(renamed).unwrap_or(path).clone();
        let text = match self.ancestor_at(path, &server_path) {
            Ok(text) => text,
            Err(ServerError::NoAccess(_)) => None,
            Err(error) => return Err(error.into()),
        };
        let lines = text.and_then(|text| Lines::of(&text));
        self.gone_texts.insert(ancestor, lines);
        Ok(())
    }

    /// Whether less than half of the lines that a file had are still in it, if it is a text.
    pub(crate) fn has_other_lines(&mut self, path: &SyncPath) -> Result<Option<bool>> {
        self.learn_gone_text(path)?;
        let Place::At(place) = self.place(path) else {
            return Ok(None);
        };
        let here = self.vault.read_bytes(&place).ok();
        let here = here.and_then(|here| Lines::of(&here.bytes));
        let old = self.gone_text(path).zip(here.as_ref());
        Ok(old.map(|(old, new)| old.kept_in(new).is_none()))
    }

    /// Whether the file here at `to` has the text that a file had at `from`, or half of its lines.
    pub(crate) fn is_text_of(&mut self, from: &SyncPath, to: &SyncPath) -> Result<bool> {
        let Place::At(place) = self.place(to) else {
            return Ok(false);
        };
        let Ok(here) = self.vault.read_bytes(&place) else {
            return Ok(false);
        };
        let ancestor = self.store.file(from).and_then(|record| record.ancestor);
        if ancestor == Some(ContentHash::of(&here.bytes)) {
            return Ok(true);
        }
        self.learn_gone_text(from)?;
        let here = Lines::of(&here.bytes);
        let old = self.gone_text(from).zip(here.as_ref());
        Ok(old.is_some_and(|(old, new)| old.kept_in(new).is_some()))
    }

    /// Whether somebody put another text at the place of a note, without a word of it. The old one is
    /// at `server_path` on the server.
    pub(crate) fn is_replaced(
        &self,
        path: &SyncPath,
        place: &VaultPath,
        server_path: &SyncPath,
    ) -> Result<bool> {
        let ancestor = self.store.file(path).and_then(|record| record.ancestor);
        let Ok(here) = self.vault.read_bytes(place) else {
            return Ok(false);
        };
        if ancestor.is_none() || Some(ContentHash::of(&here.bytes)) == ancestor {
            return Ok(false);
        }
        let old = match self.ancestor_at(path, server_path) {
            Ok(Some(old)) => old,
            Ok(None) | Err(ServerError::NoAccess(_)) => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        let (Ok(old), Ok(new)) = (str::from_utf8(&old), str::from_utf8(&here.bytes)) else {
            return Ok(false);
        };
        let new: FxHashSet<_> = new.split_whitespace().collect();
        let mut old = old.split_whitespace().peekable();
        Ok(old.peek().is_some() && !old.any(|word| new.contains(word)))
    }

    /// Whether a note that is gone moved to where nothing syncs, as it was or with the same name and
    /// changes.
    pub(crate) fn left_sync(&mut self, path: &SyncPath) -> Result<bool> {
        let Some(record) = self.store.file(path) else {
            return Ok(false);
        };
        let (ancestor, size) = (record.ancestor, record.seen.map(|seen| seen.size));
        if comments_of(path).is_none() {
            return Ok(false);
        }
        let arrived = self.arrived_files(path, size)?;
        if arrived.is_empty() || self.was_deleted(path)? {
            return Ok(false);
        }
        for place in arrived {
            let is_same_name = name(place.as_str()) == name(path.as_str());
            let Local::File(seen) = self.look(&place) else {
                continue;
            };
            if seen.size > 0 && Some(seen.hash) == ancestor {
                return Ok(true);
            }
            if is_same_name {
                self.learn_gone_text(path)?;
                let content = self.vault.read_bytes(&place).ok();
                let lines = content.and_then(|content| Lines::of(&content.bytes));
                let kept = self
                    .gone_text(path)
                    .zip(lines.as_ref())
                    .and_then(|(old, new)| old.kept_in(new));
                if kept.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The files that came to where nothing syncs and have the name of `path`, or its size.
    fn arrived_files(&self, path: &SyncPath, size: Option<u64>) -> Result<Vec<VaultPath>> {
        let snapshot = self.vault.get()?.snapshot();
        let is_like = |place: &VaultPath, now: u64| {
            name(place.as_str()) == name(path.as_str())
                || (size.is_none_or(|size| size == now)
                    && extension(place.as_str()) == extension(path.as_str()))
        };
        let files = snapshot
            .entries()
            .filter_map(|entry| Some((entry.path(), entry.stamp()?.size)));
        let files = files.filter(|(place, size)| {
            is_like(place, *size) && self.is_unsynced(place) && self.has_arrived(place)
        });
        Ok(files.map(|(place, _)| place.clone()).collect())
    }
}
