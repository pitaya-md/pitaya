//! Where a restricted text comes from. A rename takes the restriction of a file along, but only
//! while the server still has that file under the name that this device knows. Another device can
//! have renamed or deleted it by then, and the text here would arrive as a new file that more people
//! read. So whatever came from a restricted file goes only where its restriction went.

use language::{Text, tr};
use std::collections::BTreeSet;

use sync::{PathRule, SyncPath, wire::RemoteFile};

use vault::{Error as VaultError, VaultPath};

use crate::{
    Engine,
    engine::Outcome,
    erase::is_live,
    error::Result,
    likeness::covers,
    local::{Place, comments_of, notes_place},
    moves::TAKEN,
    note_rules::without_strangers,
    readers::new_folder,
    store::{Origin, Seen},
    trades::{has_more_readers, nearest},
};

const APART: Text = tr!(
    "it comes from a restricted note, and more people can read a note with this name. Ask \
     someone who manages the vault to restrict it, or save the text under another name"
);
const RESTRICTED: &str = "restricted";

impl Origin {
    /// Whether the restriction goes along to `to`. It stays behind when a file leaves a restricted
    /// folder, which a person does to open it to more people.
    fn goes_to(&self, to: &SyncPath) -> bool {
        self.rule == self.from.as_str()
            || covers(&self.rule, to)
            || new_folder(&self.rule, &self.from, to).is_some()
    }

    /// The same for a file with another name in the renamed folder.
    fn within(self, path: &SyncPath, to: &SyncPath) -> Self {
        let folder = new_folder(&self.rule, &self.from, path);
        let rest = folder.and_then(|folder| to.as_str().strip_prefix(folder));
        match rest.and_then(|rest| format!("{}{rest}", self.rule).parse().ok()) {
            Some(from) => Self { from, ..self },
            None => self,
        }
    }
}

impl Engine {
    /// Remembers what was restricted by the rules that are gone since the last look. They can have
    /// gone along with a file that another device renamed, or away with one that it deleted.
    pub(crate) fn follow_restrictions(&mut self) -> Result<()> {
        let now: BTreeSet<_> = self.limits().map(str::to_owned).collect();
        let known = self.known_restrictions()?;
        if known == now {
            return Ok(());
        }
        let gone: Vec<_> = known.difference(&now).collect();
        let mut came = Vec::new();
        let known = self.store.files().iter();
        for (path, record) in known.filter(|(_, record)| record.ancestor.is_some()) {
            let from = record.moved_from.as_ref().unwrap_or(path);
            let rules = gone.iter().filter(|rule| covers(rule, from));
            if let Some(rule) = rules.max_by_key(|rule| rule.len()) {
                let origin = Origin {
                    rule: (*rule).clone(),
                    from: from.clone(),
                    waiting: None,
                };
                came.push((path.clone(), origin));
            }
        }
        for (path, origin) in came {
            self.come_from(&path, origin)?;
            self.note(&path, true)?;
        }
        let now = serde_json::to_string(&now)
            .map_err(|error| crate::Error::InvalidState(error.to_string()))?;
        self.store.set_fact(RESTRICTED, &now)
    }

    /// The restrictions at the last look, also without a connection.
    fn known_restrictions(&self) -> Result<BTreeSet<String>> {
        let known = self.store.fact(RESTRICTED)?.unwrap_or_default();
        Ok(serde_json::from_str(&known).unwrap_or_default())
    }

    /// The nearest restriction of a path, also without a connection.
    fn rule_of(&self, path: &SyncPath) -> Result<Option<String>> {
        let known = match &self.access {
            Some(_) => self.limits().map(str::to_owned).collect(),
            None => self.known_restrictions()?,
        };
        let rules = known.into_iter().filter(|rule| covers(rule, path));
        Ok(rules.max_by_key(String::len))
    }

    fn come_from(&mut self, path: &SyncPath, origin: Origin) -> Result<()> {
        if self.store.origins().contains_key(path) || !origin.goes_to(path) {
            return Ok(());
        }
        self.store.set_origin(path, origin)
    }

    /// Whether a restriction holds for the text here, or did before another device changed the name.
    pub(crate) fn is_restricted(&self, path: &SyncPath) -> Result<bool> {
        Ok(self.store.origins().contains_key(path)
            || self.rule_of(&self.server_path(path))?.is_some())
    }

    /// Remembers the restriction of a file whose name here cannot reach the server.
    pub(crate) fn part_from(&mut self, path: &SyncPath, from: &SyncPath) -> Result<()> {
        let Some(rule) = self.rule_of(from)? else {
            return Ok(());
        };
        let from = from.clone();
        let waiting = None;
        self.come_from(
            path,
            Origin {
                rule,
                from,
                waiting,
            },
        )
    }

    /// Remembers the restriction of a file whose folder got another name. The server cannot tell
    /// that from both names of the file, and another device can have made a folder with the new one.
    pub(crate) fn follow_folder(
        &mut self,
        path: &SyncPath,
        from: &SyncPath,
        folder: &VaultPath,
        was_renamed: bool,
    ) -> Result<()> {
        let is_whole = |rule: &str| {
            let below = rule.strip_prefix(folder.as_str());
            below.is_some_and(|below| below.starts_with('/'))
        };
        if was_renamed || self.rule_of(from)?.is_some_and(|rule| is_whole(&rule)) {
            self.part_from(path, from)?;
        }
        Ok(())
    }

    /// The restriction of a file goes along with a rename here, unless the person took the file out
    /// of a restricted folder.
    pub(crate) fn move_origin(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        let Some(origin) = self.store.origins().get(from).cloned() else {
            return Ok(());
        };
        self.store.forget_origin(from)?;
        self.come_from(to, origin.within(from, to))
    }

    /// Finds where texts went that wait here and that the server never had.
    pub(crate) fn find_waiting_texts(&mut self) -> Result<()> {
        let origins = self.store.origins().iter();
        let origins = origins.filter_map(|(path, origin)| Some((path.clone(), origin.waiting?)));
        for (from, waiting) in origins.collect::<Vec<_>>() {
            if self.store.file(&from).is_some() || !self.looks_missing(&from) {
                continue;
            }
            let mut new = self.store.todos().keys();
            let to = new.find(|path| {
                self.store.file(path).is_none() && self.hash_at(path) == Some(waiting)
            });
            if let Some(to) = to.cloned() {
                self.move_origin(&from, &to)?;
            }
        }
        Ok(())
    }

    /// The vault can report the new name of a file that another program renamed before it reports the
    /// old one as gone. A new file must not go out before it is known where restricted ones are.
    pub(crate) fn miss_restricted(&mut self) -> Result<Vec<SyncPath>> {
        let is_known = |path: &SyncPath| self.store.file(path).is_some();
        if self.store.todos().keys().all(is_known) {
            return Ok(Vec::new());
        }
        let rules: Vec<_> = self.limits().collect();
        let vault = self.vault.get()?;
        let is_gone = |path: &SyncPath| match self.place(path) {
            Place::At(place) => matches!(vault.stat(&place), Err(VaultError::NotFound(_))),
            Place::Ignored | Place::Refused(_) => false,
        };
        let mut gone = Vec::new();
        for (path, record) in self.store.files() {
            let there = record.moved_from.as_ref().unwrap_or(path);
            let is_restricted = rules.iter().any(|rule| covers(rule, there))
                || self.store.origins().contains_key(path);
            if is_restricted && is_gone(path) {
                gone.push(path.clone());
            }
        }
        for path in &gone {
            if !self.store.todos().contains_key(path) {
                self.note(path, false)?;
            }
        }
        Ok(gone)
    }

    /// Lets a file go only to where the restriction of another one goes, which it can be.
    pub(crate) fn may_come_from(&mut self, path: &SyncPath, from: &SyncPath) -> Result<()> {
        match self.store.origins().get(from).cloned() {
            Some(origin) => self.come_from(path, origin.within(from, path)),
            None => self.part_from(path, &self.server_path(from)),
        }
    }

    /// Whether a rule keeps the text where `from` is, and does not hold for `path`.
    pub(crate) fn brings_restriction(&self, path: &SyncPath, from: &SyncPath) -> bool {
        let nearest = |path: &SyncPath| {
            let rules = self.limits().filter(|rule| covers(rule, path));
            rules.max_by_key(|rule| rule.len()).map(str::to_owned)
        };
        nearest(from).is_some_and(|rule| {
            let is_same = nearest(path).as_ref() == Some(&rule);
            let from = from.clone();
            !is_same
                && Origin {
                    rule,
                    from,
                    waiting: None,
                }
                .goes_to(path)
        })
    }

    /// Whether nobody reads what is at `path` who may not read what the rule restricts at `from`. Only
    /// who manages the vault can tell.
    fn is_closed_like(&self, rule: &str, from: &SyncPath, path: &SyncPath) -> bool {
        self.overview.as_ref().is_some_and(|overview| {
            let known = nearest(overview, from);
            overview.role.is_manager()
                && known.is_some_and(|known| known.restricted && known.path == rule)
                && !has_more_readers(overview, from, path)
        })
    }

    /// Whether the text of a renamed file may join another one that has the new name on the server.
    pub(crate) fn can_join(&self, path: &SyncPath, from: &SyncPath) -> Result<bool> {
        let is_closed = |rule: String| self.is_closed_like(&rule, from, path);
        Ok(!self.brings_restriction(path, from) || self.rule_of(from)?.is_some_and(is_closed))
    }

    /// The one gate for every text that goes to the server or joins one from there: a file that came
    /// from a restricted one waits as long as more people could read it at `path`. Its comments
    /// quote it, so they wait with it.
    pub(crate) fn stays_apart(
        &mut self,
        path: &SyncPath,
        local: Option<Seen>,
        remote: Option<&RemoteFile>,
    ) -> Result<Option<Outcome>> {
        let note = notes_place(path);
        // Another device may have given the name to another file, and the restriction away with it.
        let ancestor = self.store.file(path).and_then(|record| record.ancestor);
        let is_changed = local.is_some_and(|local| Some(local.hash) != ancestor);
        let is_changed_there = remote.is_none_or(|remote| remote.checksum != ancestor);
        if ancestor.is_some() && is_changed && is_changed_there && self.rule_of(&note)?.is_some() {
            self.forget_access();
            self.access()?;
        }
        let Some(origin) = self.store.origins().get(&note).cloned() else {
            return Ok(None);
        };
        if note == *path
            && let Some(remote) = remote
            && self.is_same_file(path, remote)?
        {
            // Before the restriction has the new name here, it would not be missed there later.
            self.forget_access();
            self.access()?;
            self.store.forget_origin(path)?;
            if let Some(comments) = comments_of(path) {
                self.note(&comments, true)?;
            }
            return Ok(None);
        }
        let Some(local) = local else {
            self.store.forget_origin(path)?;
            return Ok(None);
        };
        let record = self.store.file(path);
        if record.is_some_and(|record| record.is_certain() && record.ancestor == Some(local.hash)) {
            return Ok(None);
        }
        self.recent_access()?;
        let rules = self.limits().filter(|rule| covers(rule, &note));
        let nearest = rules.max_by_key(|rule| rule.len());
        let is_closed = nearest.is_some_and(|rule| {
            let came_along = new_folder(&origin.rule, &origin.from, &note);
            rule == origin.rule || rule == note.as_str() || Some(rule) == came_along
        });
        let is_closed = is_closed || self.is_closed_like(&origin.rule, &origin.from, &note);
        if is_closed {
            return Ok(None);
        }
        let is_manager = self.overview.as_ref();
        let is_manager = is_manager.is_some_and(|overview| overview.role.is_manager());
        // Who wrote a text that is there already would lose it.
        let is_taken = is_manager && self.info(&note)?.is_some_and(|there| is_live(&there));
        if is_manager && !is_taken {
            self.restrict_like(&note, &origin)?;
            return Ok(None);
        }
        if note == *path && origin.waiting != Some(local.hash) {
            let waiting = Some(local.hash);
            self.store.set_origin(path, Origin { waiting, ..origin })?;
        }
        let reason = if is_taken { TAKEN } else { APART };
        Ok(Some(Outcome::Later(reason.into())))
    }

    /// Who manages the vault can bring the restriction along. Without the old rule nobody else gets
    /// in.
    fn restrict_like(&mut self, note: &SyncPath, origin: &Origin) -> Result<()> {
        let Some(overview) = self.overview.clone() else {
            return Ok(());
        };
        let mut rules = overview.rules.items.iter();
        let rule = rules.find(|rule| rule.restricted && rule.path == origin.rule);
        let mut known = self.store.rules().values();
        let rule = rule.or_else(|| known.find(|rule| rule.path == origin.rule));
        let entries = rule.map_or_else(Vec::new, |rule| rule.entries.clone());
        let closed = PathRule {
            path: note.to_string(),
            restricted: true,
            entries,
        };
        let closed = without_strangers(&closed, &overview);
        let client = self.files.client();
        client.put_rule(self.files.vault(), &closed.for_comments())?;
        client.put_rule(self.files.vault(), &closed)?;
        self.forget_access();
        self.access()?;
        self.tell_closed(note.as_str(), None)
    }

    /// Whether the server has the file that this device knows, and not another one with its name.
    pub(crate) fn is_same_file(&self, path: &SyncPath, there: &RemoteFile) -> Result<bool> {
        let Some(record) = self.store.file(path) else {
            return Ok(false);
        };
        let Some(ancestor) = record.ancestor else {
            return Ok(true);
        };
        let server_path = record.moved_from.as_ref().unwrap_or(path);
        Ok(there.checksum == Some(ancestor) || !self.is_another_there(server_path, ancestor)?)
    }
}
