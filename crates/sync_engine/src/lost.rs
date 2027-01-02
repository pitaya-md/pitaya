//! Files that the person may no longer open. The copy here goes to the trash, and no text of it is
//! sent again, because the place where it was can be open to more people by now.

use language::{Text, tr};
use sync::{ContentHash, PathMap, SyncPath};
use sync_client::Error as ServerError;
use vault::VaultPath;

use crate::{
    ActivityKind, Engine,
    engine::Outcome,
    error::Result,
    local::Local,
    moves::{follow, moved},
    remote::{PAGE, in_order},
    store::Seen,
};

const WITHHELD: Text =
    tr!("it comes from a file that you can no longer open. To sync it, save it under another name");
const UNSENT: Text = tr!("with changes that were never sent");

/// The name of a file, in two parts, without the number that a copy gets when its name is taken.
fn name_of(path: &SyncPath) -> (&str, &str) {
    let path = path.as_str();
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let stem = match stem.rsplit_once(' ') {
        Some((stem, number)) if number.parse::<u32>().is_ok() => stem,
        _ => stem,
    };
    (stem, extension)
}

impl Engine {
    /// Remembers which files became unreadable. Until the server has a file there that the person
    /// can open, nothing at these paths is sent.
    pub(crate) fn remember_lost(&mut self) -> Result<()> {
        let access = self.access()?;
        let lost: Vec<_> = self
            .store
            .files()
            .iter()
            .filter(|(path, record)| !access.can_read(record.moved_from.as_ref().unwrap_or(path)))
            .map(|(path, record)| (path.clone(), record.clone()))
            .collect();
        for (path, record) in lost {
            if let Some(from) = &record.moved_from {
                self.store.lose(from, record.ancestor)?;
            }
            self.store.lose(&path, record.ancestor)?;
        }
        Ok(())
    }

    pub(crate) fn lose(&mut self, path: &SyncPath) -> Result<()> {
        let content = self.store.file(path).and_then(|record| record.ancestor);
        self.store.lose(path, content)
    }

    /// Ends the wait of a path where the server has a file that the person can open, once the file
    /// here is recorded as the same one. Before that, a copy out of the trash would count as a new
    /// note as soon as the one on the server gets another name.
    pub(crate) fn end_loss(&mut self, path: &SyncPath) -> Result<()> {
        if self.store.file(path).is_some() {
            self.store.regain(path)?;
        }
        Ok(())
    }

    /// Follows the renames since the last time. A list of all files says only that a file is gone,
    /// and not that it moved, maybe out of reach.
    pub(crate) fn follow_changes(&self) -> Result<PathMap<SyncPath>> {
        let mut renames = self.store.renames().clone();
        let Some(mut cursor) = self.store.cursor()? else {
            return Ok(renames);
        };
        loop {
            let page = match self.files.changes(Some(cursor), PAGE) {
                Err(ServerError::CursorExpired) => return Ok(renames),
                page => page?,
            };
            for change in in_order(&page) {
                follow(&mut renames, change, |path| self.has_record_of(path));
            }
            match page.last_event.filter(|&last| last > cursor) {
                Some(last) if page.len() >= PAGE => cursor = last,
                _ => return Ok(renames),
            }
        }
    }

    /// Clears away a file that the server no longer lets the person open. Returns whether there is
    /// nothing more to do with it now.
    pub(crate) fn clear_lost(&mut self, path: &SyncPath, place: &VaultPath) -> Result<bool> {
        let Some(record) = self.store.file(path) else {
            return Ok(false);
        };
        let is_renamed = record.moved_from.is_some();
        let server_path = record.moved_from.clone().unwrap_or_else(|| path.clone());
        // The comments of a note go to the trash with it.
        if place.is_config() || self.access()?.can_read(&server_path) {
            return Ok(false);
        }
        match self.info(&server_path) {
            Err(ServerError::NoAccess(_)) => {}
            Ok(_) if !is_renamed => return Ok(false),
            Ok(_) => {
                self.forget_access();
                self.again(path)?;
                return Ok(true);
            }
            Err(error) => {
                let outcome = self.outcome_of(error)?;
                self.finish(path, outcome)?;
                return Ok(true);
            }
        }
        if self.recent_access()?.can_read(&server_path) {
            self.again(path)?;
            return Ok(true);
        }
        let outcome = self.trash_lost(path, place)?;
        self.finish(path, outcome)?;
        Ok(true)
    }

    fn trash_lost(&mut self, path: &SyncPath, place: &VaultPath) -> Result<Outcome> {
        let Some(record) = self.store.file(path).cloned() else {
            return Ok(Outcome::Again);
        };
        let seen = match self.look(place) {
            Local::File(seen) => seen,
            Local::Missing => {
                self.store.remove_file(path)?;
                return Ok(Outcome::Done);
            }
            Local::Blocked(reason) => return Ok(Outcome::Later(reason)),
        };
        if let Some(from) = &record.moved_from {
            self.store.lose(from, record.ancestor)?;
        }
        self.store.lose(path, Some(seen.hash))?;
        // A crash from here on must not look like a deletion by the person.
        self.store
            .update_file(path, |record| record.is_doubtful = true)?;
        if let Some(outcome) = self.move_to_trash(place, seen.hash)? {
            return Ok(outcome);
        }
        self.live.remove(path);
        self.room_texts.remove(path);
        self.lost += 1;
        self.store.remove_file(path)?;
        let detail = if record.ancestor == Some(seen.hash) {
            ""
        } else {
            UNSENT.as_str()
        };
        self.logged(Outcome::Done, ActivityKind::Lost, path, detail)
    }

    /// What to do instead of sending a file that the server does not have, when its text comes from
    /// one that the person lost.
    pub(crate) fn withhold(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        seen: Seen,
    ) -> Result<Option<Outcome>> {
        if !self.store.is_lost(path) {
            let is_same = |(lost, content): (&SyncPath, &Option<ContentHash>)| {
                *content == Some(seen.hash) && name_of(lost) == name_of(path)
            };
            if seen.size == 0 || !self.store.lost().iter().any(is_same) {
                return Ok(None);
            }
            self.store.lose(path, Some(seen.hash))?;
        }
        if self.store.file(path).is_some() && !place.is_config() {
            return self.trash_lost(path, place).map(Some);
        }
        Ok(Some(Outcome::Later(WITHHELD.into())))
    }

    /// What was lost stays so when its folder gets another name.
    pub(crate) fn follow_lost(&mut self, from: &VaultPath, to: &VaultPath) -> Result<()> {
        let below: Vec<_> = self
            .store
            .lost()
            .iter()
            .filter(|(path, _)| path.as_str() != from.as_str())
            .filter_map(|(path, content)| {
                Some((moved(path, from.as_str(), to.as_str())?, *content))
            })
            .collect();
        for (path, content) in below {
            self.store.lose(&path, content)?;
        }
        Ok(())
    }
}
