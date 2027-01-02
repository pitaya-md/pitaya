//! What the server has.

use std::cmp::Reverse;

use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    Access, ContentHash, DeviceId, EventId, PathMap, SyncPath,
    wire::{ChangePage, FileVersion, RemoteChange, RemoteChangeKind, RemoteFile},
};
use sync_client::{Error as ServerError, FileIndex};
use vault::{VaultPath, VersionHash};

use crate::{
    ActivityKind, Engine, Error,
    erase::is_erased,
    error::Result,
    local::{Local, Place},
    moves::follow,
    store::{FileRecord, Mark, Origin, Todo},
};

pub(crate) const PAGE: usize = 100;
/// With more files to ask for, one list is cheaper than a request for each.
const ASKED_ONE_BY_ONE: usize = 20;
/// How many versions of a file the server keeps.
const KEPT_VERSIONS: usize = 50;
const KEY_SAMPLES: usize = 3;
/// The fact with the identity of the event at the cursor. It is empty while that is not known.
const LAST_EVENT: &str = "last event";

/// Whether the server tells of the event that `known` came from.
fn is_same_event(known: &str, change: &RemoteChange) -> bool {
    let mut known = known.splitn(3, ' ');
    let (version, device, path) = (known.next(), known.next(), known.next());
    let there = change.device_id.as_ref().map(DeviceId::as_str);
    // A server that stops telling the device did not go back.
    let has_same_device = there.is_none() || device == Some("") || device == there;
    version == Some(&change.version.to_string())
        && path == Some(change.path.as_str())
        && has_same_device
}

/// What the server says of one event.
enum Event {
    There(RemoteChange),
    /// It never had it, removed it a moment ago, or this person may not see it.
    Missing,
    /// It may have removed it, as it does with old events.
    Cleaned,
}

/// The changes of a page, the oldest first.
pub(crate) fn in_order(page: &ChangePage) -> Vec<&RemoteChange> {
    let mut changes: Vec<_> = page.changes.items.iter().collect();
    changes.sort_by_key(|change| change.id);
    changes
}

/// Tells an event from another one that got the same number, because the server was restored from a
/// backup that is older.
fn identity(change: &RemoteChange) -> String {
    let device = change.device_id.as_ref().map_or("", DeviceId::as_str);
    format!("{} {device} {}", change.version, change.path)
}

/// How many of the versions, the newest first, are of the file that is there now. A deletion takes a
/// number and leaves no version.
fn count_unbroken(versions: &[FileVersion]) -> usize {
    let pairs = versions.windows(2);
    let same = pairs.take_while(|pair| pair[1].version + 1 == pair[0].version);
    same.count() + 1
}

impl Engine {
    pub(crate) fn access(&mut self) -> Result<Access> {
        if let Some(access) = &self.access {
            return Ok(access.clone());
        }
        let mut overview = self.files.overview()?;
        self.follow_note_rules(&mut overview)?;
        self.follow_comment_rules(&mut overview)?;
        let access = overview.access.clone();
        let fingerprint = format!("{access:?}");
        let known = self.store.fact("access")?;
        if known.is_some_and(|known| known != fingerprint) {
            self.compare_everything_soon()?;
            // The event can be one that this person may not see any more.
            self.store.set_fact(LAST_EVENT, "")?;
        }
        self.store.set_fact("access", &fingerprint)?;
        self.schedule_access();
        self.meet_members(overview);
        self.access = Some(access.clone());
        self.follow_restrictions()?;
        Ok(access)
    }

    pub(crate) fn forget_access(&mut self) {
        self.access = None;
    }

    pub(crate) fn info(&self, path: &SyncPath) -> Result<Option<RemoteFile>, ServerError> {
        self.files.info(path)
    }

    /// Compares every file of the vault with every file on the server. The transfers follow in the
    /// next steps, and a crash in between does not lose them.
    pub(crate) fn compare_everything(&mut self) -> Result<()> {
        let index = self.files.list()?;
        self.forget_access();
        let access = self.access()?;
        let went_back = self.went_back(index.latest_event)?;
        let mut renames = self.follow_changes()?;
        self.follow_renamed_there(&mut renames)?;
        self.limits = Some(self.files.client().capabilities()?);
        self.check_key(&index)?;
        self.check_vault()?;

        if went_back {
            self.log(ActivityKind::ServerWentBack, "", "")?;
            self.store.doubt_files(|_| true)?;
        }
        let rules = self.rules.clone();
        self.store
            .doubt_files(|path| rules.ignores_file(path.as_str()) || !access.can_read(path))?;
        self.remember_lost()?;
        let out_of_reach: Vec<_> = renames
            .extract_if(.., |path, _| !access.can_read(path))
            .collect();
        for (_, from) in out_of_reach {
            self.lose(&from)?;
        }
        self.store.release_all()?;
        self.index.clear();

        let mut remote: FxHashMap<SyncPath, RemoteFile> = FxHashMap::default();
        for file in index.files.items {
            if self.rules.ignores_file(file.path.as_str()) || !access.can_read(&file.path) {
                continue;
            }
            if is_erased(&file) {
                if access.can_write(&file.path) {
                    self.store.mark(&file.path, Mark::Erase)?;
                    self.note(&file.path, true)?;
                }
                continue;
            }
            match file.path.recomposed() {
                Some(composed) => self.store.hold(&file.path, Some(composed))?,
                None => {
                    remote.insert(file.path.clone(), file);
                }
            }
        }
        self.scan()?;
        self.find_remote_moves(&remote, &mut renames)?;

        let mut paths: Vec<SyncPath> = remote
            .keys()
            .chain(self.store.files().keys())
            .chain(self.store.todos().keys())
            .chain(renames.keys())
            .cloned()
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let now = self.now();
        let mut todos = Vec::new();
        for path in paths {
            let file = remote.remove(&path);
            let is_equal = !self.store.todos().contains_key(&path)
                && !renames.contains_key(&path)
                && match (&file, self.store.file(&path)) {
                    (Some(file), Some(record)) => {
                        !record.is_doubtful
                            && record.sent.is_none()
                            && record.moved_from.is_none()
                            && record.version == Some(file.version)
                            && record.ancestor == file.checksum
                    }
                    (None, None) => true,
                    (None, Some(_)) => self.rules.ignores_file(path.as_str()),
                    (Some(_), None) => false,
                };
            if let (true, Some(file), Some(record)) = (went_back, &file, self.store.file(&path))
                && (record.version, record.ancestor) != (Some(file.version), file.checksum)
            {
                self.store.mark(&path, Mark::Rewound)?;
            }
            if !is_equal {
                todos.push((path.clone(), Todo::new(now, true)));
                self.index.insert(path, file);
            }
        }
        for rejected in index.files.rejected {
            log::warn!(
                "the server lists a file that cannot be read: {}",
                rejected.reason
            );
            if let Ok(path) = rejected.key.parse::<SyncPath>() {
                self.index.remove(&path);
                todos.push((path, Todo::new(now, true)));
            }
        }
        let mut facts = vec![("compared", crate::store::milliseconds(now).to_string())];
        if let Some(latest) = index.latest_event {
            facts.push(("cursor", latest.to_string()));
            let event = match self.event(latest)? {
                Event::There(event) => identity(&event),
                Event::Missing | Event::Cleaned => String::new(),
            };
            facts.push((LAST_EVENT, event));
        }
        self.store.take_changes(todos, renames, &facts)?;
        self.schedule_server_look();
        Ok(())
    }

    /// Whether the server lacks something that it had when this device asked the last time. New events
    /// continue from where the backup ended, so the number of the latest one does not always tell.
    ///
    /// A wrong yes brings back what someone deleted, so a doubt counts as no.
    fn went_back(&mut self, latest: Option<EventId>) -> Result<bool> {
        let Some((cursor, latest)) = self.store.cursor()?.zip(latest) else {
            return Ok(false);
        };
        let has_events = latest > EventId(0);
        if has_events && cursor > latest {
            return Ok(true);
        }
        let Some(known) = self.last_event()? else {
            return Ok(false);
        };
        match self.event(cursor)? {
            Event::There(event) => Ok(!is_same_event(&known, &event)),
            Event::Missing => self.never_had(cursor),
            Event::Cleaned => Ok(false),
        }
    }

    /// Whether an event that the server does not show is none that it removed or hides. It removes
    /// the oldest ones first.
    fn never_had(&mut self, event: EventId) -> Result<bool> {
        let oldest = self.files.changes(None, 1)?;
        let has_older = oldest.last_event.is_some_and(|oldest| oldest < event);
        self.forget_access();
        Ok(has_older && self.access()? == Access::Full)
    }

    /// What is known of the event at the cursor.
    fn last_event(&self) -> Result<Option<String>> {
        let known = self.store.fact(LAST_EVENT)?;
        Ok(known.filter(|known| !known.is_empty()))
    }

    fn event(&self, id: EventId) -> Result<Event> {
        let page = match self.files.changes(Some(id.before()), 1) {
            Err(ServerError::CursorExpired) => return Ok(Event::Cleaned),
            page => page?,
        };
        let same = |change: &&RemoteChange| change.id == Some(id);
        let found = in_order(&page).into_iter().find(same).cloned();
        Ok(found.map_or(Event::Missing, Event::There))
    }

    fn find_remote_moves(
        &self,
        remote: &FxHashMap<SyncPath, RemoteFile>,
        renames: &mut PathMap<SyncPath>,
    ) -> Result<()> {
        renames.retain(|to, from| self.store.file(to).is_none() && self.store.file(from).is_some());
        let found = |(to, _): &(&SyncPath, &SyncPath)| remote.contains_key(*to);
        let followed: FxHashSet<_> = renames.iter().filter(found).map(|(_, from)| from).collect();
        let mut gone: FxHashMap<ContentHash, SyncPath> = FxHashMap::default();
        for (path, record) in self.store.files() {
            if let Some(ancestor) = record.ancestor
                && !followed.contains(path)
                && remote
                    .get(path)
                    .is_none_or(|file| file.checksum != Some(ancestor))
            {
                gone.insert(ancestor, path.clone());
            }
        }
        for (path, file) in remote {
            if self.store.file(path).is_none()
                && !renames.contains_key(path)
                && file.size != Some(0)
                && let Some(checksum) = file.checksum
                && let Some(from) = gone.remove(&checksum)
                && (!remote.contains_key(&from) || self.is_another_there(&from, checksum)?)
            {
                renames.retain(|_, known| *known != from);
                renames.insert(path.clone(), from);
            }
        }
        Ok(())
    }

    /// Whether the file on the server only took the name of the one here. The versions go along with
    /// a rename, so the text that both sides started from is not among those of the new file.
    pub(crate) fn is_another_there(&self, path: &SyncPath, ancestor: ContentHash) -> Result<bool> {
        let versions = self.versions(path)?;
        let unbroken = count_unbroken(&versions);
        let mut own = versions.iter().take(unbroken);
        // The oldest versions of the same file can be gone.
        let was_restricted = |origin: &Origin| origin.from == *path;
        let may_lack_some =
            unbroken >= KEPT_VERSIONS && !self.store.origins().values().any(was_restricted);
        Ok(!own.any(|version| version.checksum == Some(ancestor)) && !may_lack_some)
    }

    /// Reads the changes since the last time.
    pub(crate) fn ask_for_changes(&mut self) -> Result<()> {
        let Some(mut cursor) = self.store.cursor()? else {
            return self.compare_everything();
        };
        loop {
            let known = self.last_event()?;
            let since = known.as_ref().map_or(cursor, |_| cursor.before());
            let page = match self.files.changes(Some(since), PAGE) {
                Err(ServerError::CursorExpired) if known.is_some() => {
                    self.store.set_fact(LAST_EVENT, "")?;
                    continue;
                }
                Err(ServerError::CursorExpired) => return self.compare_everything(),
                page => page?,
            };
            let (new, old): (Vec<_>, Vec<_>) = in_order(&page)
                .into_iter()
                .partition(|change| change.id > Some(cursor));
            if let Some(known) = known
                && !old.last().is_some_and(|event| is_same_event(&known, event))
            {
                return self.compare_everything();
            }
            if page.is_empty() || page.last_event == Some(cursor) {
                break;
            }
            let Some(last) = page.last_event.filter(|&last| last > cursor) else {
                return self.compare_everything();
            };
            let mut todos = Vec::new();
            let mut renames = self.store.renames().clone();
            let event = new.last().filter(|change| change.id == Some(last));
            let event = event.copied().map(identity).unwrap_or_default();
            for change in new {
                self.take_remote_change(change, &mut todos, &mut renames)?;
            }
            for rejected in &page.changes.rejected {
                log::warn!(
                    "the server reports a file that cannot be read: {}",
                    rejected.reason
                );
            }
            let facts = [("cursor", last.to_string()), (LAST_EVENT, event)];
            self.store.take_changes(todos, renames, &facts)?;
            cursor = last;
            if page.len() < PAGE {
                break;
            }
        }
        self.access()?;
        self.schedule_server_look();
        Ok(())
    }

    fn take_remote_change(
        &mut self,
        change: &RemoteChange,
        todos: &mut Vec<(SyncPath, Todo)>,
        renames: &mut PathMap<SyncPath>,
    ) -> Result<()> {
        if let Some(composed) = change.path.recomposed() {
            let exists = change.kind != RemoteChangeKind::Deleted;
            return self.store.hold(&change.path, exists.then_some(composed));
        }
        if change.kind == RemoteChangeKind::Deleted {
            self.expect_rule_to_go(&change.path)?;
            if self.store.rules().contains_key(&change.path) {
                self.forget_access();
            }
        }
        let now = self.now();
        let mut note = |engine: &mut Self, path: &SyncPath| {
            engine.index.remove(path);
            let mut todo = Todo::new(now, true);
            if let Some(known) = engine.store.todos().get(path) {
                todo.first = known.first;
            }
            todos.push((path.clone(), todo));
        };
        if let RemoteChangeKind::Renamed { from: Some(from) } = &change.kind {
            if from.recomposed().is_some() {
                self.store.hold(from, None)?;
            } else {
                follow(renames, change, |path| self.has_record_of(path));
                self.follow_renamed_there(renames)?;
                note(self, from);
            }
        }
        if self.is_out_of_reach(&change.path)? {
            if let Some(from) = renames.swap_remove(&change.path) {
                self.lose(&from)?;
            }
            return Ok(());
        }
        let own_device = self.files.client().device_id()?;
        let is_own = change.device_id.as_ref() == Some(&own_device);
        let is_known = match self.store.file(&change.path) {
            Some(record) => {
                (is_own || change.kind == RemoteChangeKind::Updated)
                    && change.kind != RemoteChangeKind::Deleted
                    && record.version >= Some(change.version)
                    && record.sent.is_none()
                    && record.moved_from.is_none()
            }
            None => {
                change.kind == RemoteChangeKind::Deleted
                    && !self.store.todos().contains_key(&change.path)
                    && !renames.contains_key(&change.path)
            }
        };
        if is_known {
            renames.swap_remove(&change.path);
        } else {
            note(self, &change.path);
        }
        Ok(())
    }

    /// Whether the file is nothing to this device: the person may not read it, and nothing of it is
    /// here. A change of the access compares everything again.
    pub(crate) fn is_out_of_reach(&mut self, path: &SyncPath) -> Result<bool> {
        Ok(self.store.file(path).is_none()
            && self.looks_missing(path)
            && !self.access()?.can_read(path))
    }

    /// Fetches one list when many files of the next step are unknown. The list also serves the
    /// steps after it, so it is not fetched before the files of the last one are used up: another
    /// device that uploads a whole vault reports changes all the time.
    pub(crate) fn ask_for_many(&mut self, batch: &[SyncPath]) -> Result<()> {
        let todos = self.store.todos();
        let is_unknown = |path: &SyncPath| {
            !self.index.contains_key(path) && todos.get(path).is_some_and(|todo| todo.asks_server)
        };
        if batch.iter().filter(|path| is_unknown(path)).count() <= ASKED_ONE_BY_ONE {
            return Ok(());
        }
        let unknown: Vec<_> = todos
            .keys()
            .filter(|path| is_unknown(path))
            .cloned()
            .collect();
        let mut remote: FxHashMap<_, _> = self
            .files
            .list()?
            .files
            .items
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect();
        for path in unknown {
            let file = remote.remove(&path);
            self.index.insert(path, file);
        }
        Ok(())
    }

    /// Opens a few files before anything is sent, so that a wrong key never encrypts a vault.
    fn check_key(&mut self, index: &FileIndex) -> Result<()> {
        if self.store.fact("key")?.is_some() {
            return Ok(());
        }
        let mut files: Vec<_> = index.files.items.iter().collect();
        files.sort_by_key(|file| file.size);
        let mut refused = 0;
        for file in files {
            match self.files.download(&file.path, None) {
                Ok(_) => {
                    refused = 0;
                    break;
                }
                Err(ServerError::Crypto(_)) => refused += 1,
                Err(ServerError::NotFound | ServerError::NoAccess(_)) => {}
                Err(error) => return Err(error.into()),
            }
            if refused == KEY_SAMPLES {
                break;
            }
        }
        if refused > 0 {
            return Err(Error::WrongKey);
        }
        self.store.set_fact("key", "checked")
    }

    /// Brings a record in line with what is known about both sides now, before they are compared.
    pub(crate) fn update_record(
        &mut self,
        path: &SyncPath,
        local: Option<ContentHash>,
        remote: Option<&RemoteFile>,
    ) -> Result<()> {
        let Some(mut record) = self.store.file(path).cloned() else {
            return Ok(());
        };
        if let Some(sent) = record.sent
            && let Some(remote) = remote
            && record.version != Some(remote.version)
        {
            let arrived = if remote.checksum == Some(sent) {
                Some(remote.version)
            } else {
                self.own_version_with(path, sent, record.version)?
            };
            if let Some(version) = arrived {
                record.version = Some(version);
                record.ancestor = Some(sent);
            }
            record.sent = None;
        }
        if record.is_doubtful {
            if local.is_none() || remote.is_none() {
                self.store.remove_file(path)?;
                return Ok(());
            }
            record.is_doubtful = false;
        }
        if remote.is_some_and(|remote| record.version > Some(remote.version)) {
            self.store.remove_file(path)?;
            return Ok(());
        }
        self.store.set_file(path, record)
    }

    /// Looks for the text that both sides started from, after the server went back. The version that
    /// this device knows can be gone, or another text can have its number. Both sides had the texts
    /// that the server still has and the history here too. Without one, nothing is known to be old,
    /// so the merge keeps what both have.
    pub(crate) fn find_base_again(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
    ) -> Result<(), Error> {
        let Some(record) = self.store.file(path).cloned() else {
            return self.store.unmark(path, Mark::Rewound);
        };
        let there = self.versions(path)?;
        let is_known = |version: &FileVersion| {
            Some(version.version) == record.version && version.checksum == record.ancestor
        };
        if !there.iter().any(is_known) {
            let here = match self.look(place) {
                Local::File(seen) => Some(seen.hash),
                Local::Missing | Local::Blocked(_) => None,
            };
            let history = self.vault.get()?.versions(place)?;
            let was_here = |text: ContentHash| {
                let start = VersionHash::parse(&text.to_string());
                here == Some(text)
                    || history
                        .iter()
                        .any(|kept| Some(&kept.hash) == start.as_ref())
            };
            let base = there.iter().find_map(|version| {
                let text = version.checksum.filter(|text| was_here(*text))?;
                Some((version.version, text))
            });
            let (version, ancestor) = base.unzip();
            self.store.set_file(
                path,
                FileRecord {
                    version,
                    ancestor,
                    sent: None,
                    ..record
                },
            )?;
        }
        self.store.unmark(path, Mark::Rewound)
    }

    /// The version with this content that this device sent after `after`. Another file with the same
    /// text can have taken the path since then, and it brings its versions along. A new file has no
    /// `after`: its path was free, and only versions without a gap up to the newest one are of the
    /// file that is there now, because a deletion takes a number and leaves no version.
    fn own_version_with(
        &self,
        path: &SyncPath,
        content: ContentHash,
        after: Option<u64>,
    ) -> Result<Option<u64>, ServerError> {
        let own_device = self.files.client().device_id()?;
        let versions = self.versions(path)?;
        let unbroken = count_unbroken(&versions);
        let version = versions.iter().enumerate().find(|(index, version)| {
            version.checksum == Some(content)
                && after.map_or(*index < unbroken, |after| version.version > after)
                && version.device_id.as_ref() == Some(&own_device)
        });
        Ok(version.map(|(_, version)| version.version))
    }

    pub(crate) fn version_where(
        &self,
        path: &SyncPath,
        is_wanted: impl Fn(&FileVersion) -> bool,
    ) -> Result<Option<u64>, ServerError> {
        let versions = self.versions(path)?;
        let version = versions.iter().find(|version| is_wanted(version));
        Ok(version.map(|version| version.version))
    }

    fn versions(&self, path: &SyncPath) -> Result<Vec<FileVersion>, ServerError> {
        match self.files.history(path) {
            Err(ServerError::NotFound) => Ok(Vec::new()),
            Ok(mut versions) => {
                versions.sort_by_key(|version| Reverse(version.version));
                Ok(versions)
            }
            Err(error) => Err(error),
        }
    }

    /// The content that both sides started from, if this device or the server still has it.
    pub(crate) fn ancestor(&self, path: &SyncPath) -> Result<Option<Vec<u8>>, ServerError> {
        self.ancestor_at(path, path)
    }

    /// The same for a file that has another path on the server.
    pub(crate) fn ancestor_at(
        &self,
        path: &SyncPath,
        server_path: &SyncPath,
    ) -> Result<Option<Vec<u8>>, ServerError> {
        let Some(record) = self.store.file(path) else {
            return Ok(None);
        };
        let Some(ancestor) = record.ancestor else {
            return Ok(None);
        };
        if let Some(start) = self.start(ancestor) {
            return Ok(Some(start));
        }
        if let Some(version) = record.version {
            match self.files.download(server_path, Some(version)) {
                Ok(content) if content.hash == ancestor => return Ok(Some(content.bytes)),
                Ok(_) | Err(ServerError::NotFound | ServerError::Crypto(_)) => {}
                Err(error) => return Err(error),
            }
        }
        let has_ancestor = |version: &FileVersion| version.checksum == Some(ancestor);
        let Some(version) = self.version_where(server_path, has_ancestor)? else {
            return Ok(None);
        };
        match self.files.download(server_path, Some(version)) {
            Ok(content) if content.hash == ancestor => Ok(Some(content.bytes)),
            Ok(_) | Err(ServerError::NotFound | ServerError::Crypto(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn looks_missing(&self, path: &SyncPath) -> bool {
        match self.place(path) {
            Place::At(place) => matches!(self.look(&place), Local::Missing),
            Place::Ignored | Place::Refused(_) => false,
        }
    }
}
