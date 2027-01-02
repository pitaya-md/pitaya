//! Files that several people edit at once. They get the text from each other, so only one computer
//! sends the file, and nobody merges it.

use std::time::{Duration, SystemTime};

use merge::{Merge, merge_file};
use sync::{ContentHash, SyncPath, wire::RemoteFile};
use vault::{VaultPath, VersionReason};

use crate::{
    ActivityKind, Engine,
    engine::Outcome,
    erase::is_live,
    error::Result,
    lineage::Sent,
    local::{Local, Place},
    room_text::News,
    store::{FileRecord, Mark, Todo},
};

/// Another computer that still edits the file sends it within this time after the last change.
const LAST_UPLOAD: Duration = Duration::from_secs(20);
const LOOK_AGAIN: Duration = Duration::from_secs(60);
/// When to ask again whether the others can be reached.
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(5);

/// What this computer does with the file of a note that is shared live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveRole {
    /// The file has the text of everyone, and this computer sends it.
    Leader,
    /// The file has the text of everyone, and another computer sends it.
    Follower,
    /// There is no connection, so the file may lack what the others write. It waits.
    Waiting,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Live {
    Leader {
        has_base: bool,
        /// Whether another computer sent the file until now, so what it sent last can come late.
        takes_over: bool,
    },
    Follower,
    Waiting,
    /// It was shared until now.
    Left {
        /// `None` until the server was asked what it has.
        left: Option<Left>,
    },
}

impl Live {
    /// Waits for the app to say who sends the file now.
    pub fn wait(&mut self) {
        if matches!(self, Self::Leader { .. } | Self::Follower) {
            *self = Self::Waiting;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Left {
    until: SystemTime,
    here: Option<ContentHash>,
    version: u64,
    there: Option<ContentHash>,
}

/// Whether one text can become the other only by additions.
fn has_all_of(whole: &[u8], part: &[u8]) -> bool {
    let mut whole = whole.iter();
    part.iter().all(|byte| whole.any(|other| other == byte))
}

impl Engine {
    /// Says what to do with a file from now on. `None` syncs it like any other, after the others had
    /// the time to send what they have. Save the file before. The role goes along when the file
    /// gets another name here. After a new name from elsewhere it waits until this is called again.
    pub fn set_live_role(&mut self, path: &SyncPath, role: Option<LiveRole>) -> Result<()> {
        let given = path;
        let path = &self.live_name(given);
        // Under the old name the app is not with the others yet, so it cannot send what they have.
        let role = role.map(|role| {
            if path == given {
                role
            } else {
                LiveRole::Waiting
            }
        });
        let known = self.live.get(path).copied();
        let next = match (known, role) {
            (Some(leader @ Live::Leader { .. }), Some(LiveRole::Leader)) => leader,
            (_, Some(LiveRole::Leader)) => Live::Leader {
                has_base: false,
                takes_over: matches!(known, Some(Live::Follower)),
            },
            (_, Some(LiveRole::Follower)) => Live::Follower,
            (_, Some(LiveRole::Waiting)) => Live::Waiting,
            (Some(left @ Live::Left { .. }), None) => left,
            (
                Some(
                    Live::Follower
                    | Live::Leader {
                        has_base: false,
                        takes_over: true,
                    },
                ),
                None,
            ) => Live::Left { left: None },
            (Some(Live::Leader { .. } | Live::Waiting) | None, None) => {
                if known.is_none() {
                    return Ok(());
                }
                if matches!(known, Some(Live::Leader { .. })) {
                    self.keep_shared(path, known, Live::Waiting)?;
                }
                self.live.remove(path);
                self.room_texts.remove(path);
                self.forget_heard(path);
                return self.note(path, true);
            }
        };
        self.keep_shared(path, known, next)?;
        // Who comes back begins again with the file, which can have words that nobody else saw.
        if matches!(known, None | Some(Live::Left { .. })) && !matches!(next, Live::Left { .. }) {
            self.forget_heard(path);
            self.held_texts.remove(path);
        }
        // Before the text of the others gets into the file.
        self.store.mark(path, Mark::Live)?;
        self.live.insert(path.clone(), next);
        match next {
            Live::Leader { .. } | Live::Follower => self.enter_room(path),
            Live::Waiting | Live::Left { .. } => drop(self.room_texts.remove(path)),
        }
        if let Place::At(place) = self.place(path)
            && let Ok(text) = self.vault.read_bytes(&place)
        {
            self.hear_absences(path, &text.bytes);
        }
        self.note(path, true)?;
        // What the server has at this moment tells later what the others sent after it.
        if let (Live::Left { left: None, .. }, Place::At(place)) = (next, self.place(path))
            && let Err(error) = self.is_held_live(path, &place)
        {
            log::debug!("{path:?} was left without a look at the server: {error}");
        }
        Ok(())
    }

    /// Keeps the text that everyone had when this computer lost the others or left them. Until the
    /// app closes, others can tell what they have. After that, only this text can.
    fn keep_shared(&mut self, path: &SyncPath, known: Option<Live>, next: Live) -> Result<()> {
        let was_there = matches!(known, Some(Live::Leader { .. } | Live::Follower));
        match next {
            Live::Leader { .. } | Live::Follower => self.store.forget_shared(path),
            Live::Waiting | Live::Left { .. } if was_there => {
                let Place::At(place) = self.place(path) else {
                    return Ok(());
                };
                let Ok(blob) = self.vault.read_bytes(&place) else {
                    return Ok(());
                };
                let content = ContentHash::of(&blob.bytes);
                self.store.set_shared(path, content)?;
                self.seal_start(content, &blob.bytes)
            }
            Live::Waiting | Live::Left { .. } => Ok(()),
        }
    }

    /// Does what the sharing of a file asks for. Returns whether not to compare it now.
    pub(crate) fn is_held_live(&mut self, path: &SyncPath, place: &VaultPath) -> Result<bool> {
        let Some(live) = self.live.get(path).copied() else {
            return Ok(false);
        };
        // The others find each other by the name that the server has.
        if !self.send_rename(path)? {
            return Ok(true);
        }
        // Without the others, someone else may send the file by now. Words that go both through the
        // file and through the connection that comes back would be there twice.
        if matches!(live, Live::Leader { .. })
            && let Ok(file) = self.vault.read_bytes(place)
            && !self.notes.has_reached_others(place, file.revision)
        {
            self.look_later(path, self.now() + ASK_AGAIN)?;
            return Ok(true);
        }
        let left = match live {
            Live::Leader { has_base: true, .. } => return Ok(false),
            Live::Waiting => {
                self.look_later(path, self.now() + LOOK_AGAIN)?;
                return Ok(true);
            }
            Live::Left {
                left: Some(left), ..
            } if left.until > self.now() => {
                self.look_later(path, left.until)?;
                return Ok(true);
            }
            Live::Leader { .. } | Live::Follower | Live::Left { left: None, .. } => None,
            Live::Left { left, .. } => left,
        };
        let there = match self.info(path) {
            Ok(there) => there.filter(is_live),
            Err(error) => {
                let outcome = self.outcome_of(error)?;
                self.finish(path, outcome)?;
                return Ok(true);
            }
        };
        if matches!(live, Live::Follower) {
            self.hear_file(path, place)?;
        }
        let here = match self.look(place) {
            Local::File(seen) => Some(seen.hash),
            Local::Missing | Local::Blocked(_) => None,
        };
        let same = there
            .as_ref()
            .and_then(|there| Some((there.checksum?, there.version)))
            .filter(|(content, _)| here == Some(*content));
        if let Some((content, version)) = same {
            self.settle(path, content, version)?;
        }
        let has_more_there = match &there {
            Some(there) if left.is_some() && same.is_none() => self.has_more_there(place, there)?,
            _ => false,
        };
        let news = match (live, &there) {
            (Live::Leader { .. }, Some(there)) if same.is_none() => {
                self.news_there(place, there)?
            }
            _ => News::Unknown,
        };
        if let News::MayBeLate(until) = news {
            self.look_later(path, until)?;
            return Ok(true);
        }
        match live {
            Live::Follower => {
                if same.is_some() {
                    self.finish(path, Outcome::Done)?;
                } else {
                    self.look_later(path, self.now() + LOOK_AGAIN)?;
                }
                return Ok(true);
            }
            Live::Left { left: None } if same.is_none() => {
                let until = self.now() + LAST_UPLOAD;
                let left = Left {
                    until,
                    here,
                    version: there.as_ref().map_or(0, |there| there.version),
                    there: there.and_then(|there| there.checksum),
                };
                let left = Some(left);
                self.live.insert(path.clone(), Live::Left { left });
                self.look_later(path, until)?;
                return Ok(true);
            }
            Live::Leader { takes_over, .. } => {
                let leader = Live::Leader {
                    has_base: true,
                    takes_over,
                };
                self.live.insert(path.clone(), leader);
                self.end_wait(path);
            }
            Live::Left { .. } | Live::Waiting => {
                self.store.forget_shared(path)?;
                self.live.remove(path);
                self.forget_heard(path);
            }
        }
        if let Some(there) = there {
            // The version of the server is in the file already, and waits there for a person.
            let is_undecided = (self.store.file(path)).is_some_and(|file| file.conflict.is_some());
            let is_covered = match left {
                None if matches!(news, News::FromElsewhere) => false,
                None if same.is_none() && !is_undecided => self.covers_server(place, &there)?,
                _ => !is_undecided,
            };
            let has_news = match left {
                Some(left) if same.is_none() && is_covered => {
                    self.has_news_there(place, &there, left)?
                }
                _ => false,
            };
            if same.is_none() && is_covered && !has_news {
                self.take_as_base(path, &there, here, left, has_more_there)?;
            }
            self.index.insert(path.clone(), Some(there));
        }
        Ok(false)
    }

    /// Starts the waits for shared files again, because the clock went back.
    pub(crate) fn shorten_live_waits(&mut self, now: SystemTime) {
        for live in self.live.values_mut() {
            if let Live::Left { left: Some(left) } = live {
                left.until = left.until.min(now + LAST_UPLOAD);
            }
        }
        for room in self.room_texts.values_mut() {
            room.shorten_wait(now);
        }
    }

    /// Records what the file here is based on. It has all of the shared text, so the version of the
    /// server is nothing that it would have to be merged with.
    fn take_as_base(
        &mut self,
        path: &SyncPath,
        there: &RemoteFile,
        here: Option<ContentHash>,
        left: Option<Left>,
        has_more_there: bool,
    ) -> Result<()> {
        let older = there.version.saturating_sub(1);
        let is_newer = |left: &Left| there.version > left.version;
        let (version, ancestor) = match left.filter(is_newer) {
            _ if has_more_there => (older, here),
            // The others went on, with all that is here.
            Some(left) if left.here == here => (older, here),
            Some(left) => (left.version, left.there),
            None => (there.version, there.checksum),
        };
        let seen = self.store.file(path).and_then(|record| record.seen);
        self.store.set_file(
            path,
            FileRecord {
                version: Some(version),
                ancestor,
                seen,
                ..FileRecord::default()
            },
        )
    }

    /// Whether the server has something that this computer left without. Someone wrote it alone, and
    /// the others had not merged it yet, or their merge did not get here in time.
    fn has_news_there(
        &mut self,
        place: &VaultPath,
        there: &RemoteFile,
        left: Left,
    ) -> Result<bool> {
        if self.store.adopted(&there.path)? == Some(there.version) {
            return Ok(true);
        }
        let known = self.store.file(&there.path).and_then(|file| file.version);
        if known == Some(there.version) {
            return Ok(false);
        }
        let path = &there.path;
        let Ok(here) = self.vault.read_bytes(place) else {
            return Ok(false);
        };
        let went_on =
            there.version > left.version && left.here == Some(ContentHash::of(&here.bytes));
        let newest = self.files.download(path, Some(there.version))?.bytes;
        let sent = if went_on {
            // What was gone before that can have been written here again.
            let since = known.max(Some(left.version));
            self.sent(path, &here.bytes, &newest, since, there.version)?
        } else {
            Sent::default()
        };
        let Sent::Lines(sent) = sent else {
            return Ok(false);
        };
        let missing = self.missing(path, &here.bytes, &newest, there.version)?;
        let start = self.start_of(path, &here.bytes, &newest, &sent, &missing);
        if start == newest && !went_on {
            return Ok(false);
        }
        self.start_from(path, &start, there.version)?;
        Ok(true)
    }

    /// Whether what the server has was written in the shared text. Without a proof it counts as that.
    fn news_there(&mut self, place: &VaultPath, there: &RemoteFile) -> Result<News> {
        let path = &there.path;
        let record = self.store.file(path);
        let is_undecided = record.is_some_and(|file| file.conflict.is_some());
        let had = record.and_then(|file| file.version);
        let Some(had) = had.filter(|had| !is_undecided && *had < there.version) else {
            return Ok(News::Unknown);
        };
        if self.store.adopted(path)?.is_some() {
            return Ok(News::Unknown);
        }
        let (Some(ancestor), Ok(here)) = (self.ancestor(path)?, self.vault.read_bytes(place))
        else {
            return Ok(News::Unknown);
        };
        let newest = there.version;
        let there = self.files.download(path, Some(newest))?.bytes;
        Ok(self.news_of(path, (had, &ancestor), &here.bytes, (newest, &there)))
    }

    /// Whether the text here stands for what the server has. Usually another leader sent that, and
    /// merging a text with an older state of itself would repeat words. But it can also come from
    /// someone who edited the file alone, and those changes are merged where they fit.
    fn covers_server(&mut self, place: &VaultPath, there: &RemoteFile) -> Result<bool> {
        let path = &there.path;
        let had = self.store.file(path).and_then(|file| file.version);
        if had == Some(there.version) {
            return Ok(true);
        }
        let Ok(here) = self.vault.read_bytes(place) else {
            return Ok(true);
        };
        let ancestor = self.ancestor(path)?;
        let newest = there.version;
        let there = self.files.download(path, Some(there.version))?.bytes;
        if let Merge::Clean(_) = merge_file(path.as_str(), ancestor.as_deref(), &here.bytes, &there)
        {
            return Ok(false);
        }
        // The version that this device had is made up while the file waits for its merge.
        let is_owed = self.store.adopted(path)? == Some(newest);
        let since = had.filter(|_| !is_owed);
        let sent = self.sent_lines(path, &here.bytes, &there, since, newest);
        let missing = self.missing(path, &here.bytes, &there, newest)?;
        let start = self.start_of(path, &here.bytes, &there, &sent, &missing);
        if start != there {
            self.start_from(path, &start, newest)?;
            return Ok(false);
        }
        if !has_all_of(&here.bytes, &there)
            && let Ok(text) = str::from_utf8(&there)
        {
            let vault = self.vault.get()?;
            if let Err(error) = vault.keep_version(place, text, VersionReason::External) {
                log::warn!("no version of {path:?} was kept: {error}");
                return Ok(false);
            }
            self.log(ActivityKind::KeptVersion, path.as_str(), "")?;
        }
        Ok(true)
    }

    /// Whether the server has the whole text of the file and something more. The others may have
    /// sent it just before this computer left. What this computer had once is not new.
    fn has_more_there(&self, place: &VaultPath, there: &RemoteFile) -> Result<bool> {
        let had = self.store.file(&there.path).and_then(|file| file.version);
        if had == Some(there.version) {
            return Ok(false);
        }
        let Ok(here) = self.vault.read_bytes(place) else {
            return Ok(false);
        };
        let there = self.files.download(&there.path, Some(there.version))?;
        Ok(has_all_of(&there.bytes, &here.bytes))
    }

    pub(crate) fn move_live(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        if self.store.has_mark(from, Mark::Live)? {
            self.store.mark(to, Mark::Live)?;
            self.store.unmark(from, Mark::Live)?;
        }
        if let Some(shared) = self.store.shared(from) {
            self.store.set_shared(to, shared)?;
            self.store.forget_shared(from)?;
        }
        if let Some(version) = self.store.adopted(from)? {
            self.store.mark_adopted(to, version)?;
            self.store.unmark(from, Mark::Adopted)?;
        }
        self.room_texts.remove(from);
        if let Some(texts) = self.held_texts.remove(from) {
            self.held_texts.insert(to.clone(), texts);
        }
        if let Some(live) = self.live.remove(from) {
            self.live.entry(to.clone()).or_insert(live);
            self.live_names.insert(from.clone(), to.clone());
            self.live_names.remove(to);
            if let Some(absences) = self.absences.remove(from) {
                self.absences.insert(to.clone(), absences);
            }
            if let Some(lines) = self.live_lines.remove(from) {
                self.live_lines.insert(to.clone(), lines);
            }
            if let Some(lines) = self.missed_lines.remove(from) {
                self.missed_lines.insert(to.clone(), lines);
            }
        }
        Ok(())
    }

    /// The name that a shared file has by now. The app can still give the one from before, when the
    /// file has just got another one from elsewhere.
    pub(crate) fn live_name(&self, path: &SyncPath) -> SyncPath {
        let mut name = path;
        while !self.live.contains_key(name)
            && self.store.file(name).is_none()
            && let Some(next) = self.live_names.get(name)
        {
            name = next;
        }
        if self.live.contains_key(name) {
            name
        } else {
            path
        }
        .clone()
    }

    /// Keeps in mind, also over a restart, that the file still has to be compared.
    fn look_later(&mut self, path: &SyncPath, due: SystemTime) -> Result<()> {
        let now = self.now();
        let known = self.store.todos().get(path).cloned();
        let todo = known.unwrap_or_else(|| Todo::new(now, true));
        self.store.set_todo(
            path,
            Todo {
                asks_server: true,
                due,
                ..todo
            },
        )
    }

    /// Whether it is no work for this computer that a file waits.
    pub(crate) fn is_left_to_others(&self, path: &SyncPath) -> bool {
        matches!(self.live.get(path), Some(Live::Follower | Live::Waiting))
    }
}
