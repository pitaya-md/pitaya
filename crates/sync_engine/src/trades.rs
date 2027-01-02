//! Files that traded names, such as the notes of two folders. The server keeps an access rule at a
//! path, so a text that is only sent to its new place can end up where more people read it.

use language::{Text, in_every_language, tr};
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    Access, AccessLevel, ContentHash, PathRule, Principal, RuleEntry, SyncPath, wire::VaultOverview,
};

use crate::{
    ActivityKind, Engine,
    engine::Outcome,
    erase::is_live,
    error::Result,
    likeness::covers,
    local::{Local, Place, note_of, notes_place},
    readers::{level, new_folder},
    store::{Detour, FileRecord},
};

pub(crate) const OPENS: Text = tr!(
    "it traded names with a file that more people can read. Ask someone who manages the vault to \
     restrict it there, or undo the change of names"
);
const NOTE_WAITS: Text = tr!("the note of these comments has not synced yet");
const COMMENTS_OPEN: Text = tr!(
    "the note is restricted and its comments are not yet. They sync once Pitaya runs for someone \
     who manages the vault"
);
/// No device syncs a file with this name.
const HIDDEN: &str = "Thumbs.db";
const MOVING: &str = ".moving/";

/// A file with the path that it has on the server.
struct Step {
    to: SyncPath,
    from: SyncPath,
}

/// A folder or a note that this device restricted, because it traded names with a restricted one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// Where the restricted text is now, or a folder that has nothing restricted and only got the
    /// name of a restricted one. A folder ends with `/`.
    pub path: String,
    /// The folder with nothing but notes that everyone could read before, and its earlier rule
    /// there. It is at `path` when that one has nothing restricted.
    pub reopen: Option<PathRule>,
}

/// Names that cannot reach the server, because more people would read the text of `from` then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// Folders end with `/`.
    pub from: String,
    pub to: String,
    /// Whether changing these two names once more undoes all of it.
    pub is_whole: bool,
}

/// Whether the server has a file here only while it goes to another path.
pub(crate) fn is_way(path: &SyncPath) -> bool {
    origin_of_way(path).is_some()
}

pub(crate) fn origin_of_way(way: &SyncPath) -> Option<SyncPath> {
    let from = way.as_str().strip_suffix(HIDDEN)?.strip_suffix(MOVING)?;
    from.parse().ok()
}

/// A place on the way, next to the file, where the access is the same.
fn way(from: &SyncPath) -> Option<SyncPath> {
    format!("{from}{MOVING}{HIDDEN}").parse().ok()
}

/// The access of those who may read at both places, written down for each of them.
fn common_entries(overview: &VaultOverview, from: &SyncPath, to: &SyncPath) -> Vec<RuleEntry> {
    let members = overview.members.items.iter();
    let members = members.filter(|member| !member.role.is_manager());
    let entries = members.filter_map(|member| {
        let who = (&member.user_id, member.role);
        let rules = &overview.rules.items;
        let least = level(overview, rules, who, from).min(level(overview, rules, who, to));
        (least > AccessLevel::None).then(|| RuleEntry {
            principal: Principal::User(member.user_id.clone()),
            level: least,
        })
    });
    entries.collect()
}

pub(crate) fn nearest<'a>(overview: &'a VaultOverview, path: &SyncPath) -> Option<&'a PathRule> {
    let rules = overview.rules.items.iter();
    let covering = rules.filter(|rule| covers(&rule.path, path));
    covering.max_by_key(|rule| rule.path.len())
}

/// Whether someone reads what is at `to` and not what is at `from`. In doubt someone does.
pub(crate) fn has_more_readers(overview: &VaultOverview, from: &SyncPath, to: &SyncPath) -> bool {
    if !overview.rules.rejected.is_empty()
        || !overview.members.rejected.is_empty()
        || !overview.groups.rejected.is_empty()
    {
        return true;
    }
    // Someone who joins the vault later counts too.
    let is_closed = |path| nearest(overview, path).is_some_and(|rule| rule.restricted);
    if is_closed(from) && !is_closed(to) {
        return true;
    }
    let rules = &overview.rules.items;
    overview.members.items.iter().any(|member| {
        let who = (&member.user_id, member.role);
        level(overview, rules, who, to) >= AccessLevel::View
            && level(overview, rules, who, from) < AccessLevel::View
    })
}

/// The entries that keep the text of `from` with its readers at `to`.
fn closing_entries(overview: &VaultOverview, from: &SyncPath, to: &SyncPath) -> Vec<RuleEntry> {
    match (nearest(overview, from), nearest(overview, to)) {
        (Some(rule), None) if rule.restricted => rule.entries.clone(),
        _ => common_entries(overview, from, to),
    }
}

impl Engine {
    /// Decides about the files that traded paths on this device, before any name or text of them is
    /// sent.
    pub(crate) fn settle_trades(&mut self, batch: &[SyncPath]) -> Result<()> {
        if self.has_traded_text(batch)? {
            self.find_trades()?;
        }
        self.held.clear();
        let circles = self.circles();
        let places: FxHashSet<_> = circles.iter().flatten().map(|step| &step.to).collect();
        let over = self.store.holds().keys();
        let over: Vec<_> = over
            .filter(|path| !places.contains(path))
            .cloned()
            .collect();
        for path in over {
            self.store.forget_hold(&path)?;
        }
        for circle in circles {
            self.check_halt()?;
            let now = self.now();
            let wait = circle.iter().find_map(|step| {
                let todo = self.store.todos().get(&step.to)?;
                (todo.due > now).then(|| todo.reason.clone()).flatten()
            });
            if let Some(reason) = wait {
                if in_every_language(|| OPENS.as_str()).contains(&reason.as_str()) {
                    self.hold(&circle)?;
                }
                continue;
            }
            match self.settle_trade(&circle) {
                Ok(None) => {}
                Ok(Some(outcome)) => self.put_off(&circle, &outcome)?,
                Err(crate::Error::Server(error)) => {
                    let outcome = self.outcome_of(error)?;
                    self.put_off(&circle, &outcome)?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn put_off(&mut self, circle: &[Step], outcome: &Outcome) -> Result<()> {
        for step in circle {
            self.finish(&step.to, outcome.clone())?;
        }
        Ok(())
    }

    /// Files whose places on the server still belong to each other.
    fn circles(&self) -> Vec<Vec<Step>> {
        let mut seen: FxHashSet<SyncPath> = FxHashSet::default();
        let mut circles = Vec::new();
        for start in self.store.unsent_renames() {
            let mut circle: Vec<Step> = Vec::new();
            let mut at = start.clone();
            while !seen.contains(&at)
                && let Some(from) = self
                    .store
                    .file(&at)
                    .and_then(|record| record.moved_from.clone())
            {
                seen.insert(at.clone());
                circle.push(Step {
                    to: at,
                    from: from.clone(),
                });
                at = from;
            }
            if circle.len() > 1 && at == *start {
                circles.push(circle);
            }
        }
        circles
    }

    fn text_here(&self, path: &SyncPath) -> Option<ContentHash> {
        let Place::At(place) = self.place(path) else {
            return None;
        };
        match self.look(&place) {
            Local::File(seen) if seen.size > 0 => Some(seen.hash),
            Local::File(_) | Local::Missing | Local::Blocked(_) => None,
        }
    }

    fn old_text(&self, path: &SyncPath) -> Option<ContentHash> {
        self.store.file(path).and_then(|record| record.ancestor)
    }

    pub(crate) fn server_path(&self, path: &SyncPath) -> SyncPath {
        let from = self
            .store
            .file(path)
            .and_then(|record| record.moved_from.clone());
        from.unwrap_or_else(|| path.clone())
    }

    /// Whether a text that came from the record `from` to `to` has other readers now, or is back
    /// where the server still has it.
    fn has_traded(&self, from: &SyncPath, to: &SyncPath) -> bool {
        let there = self.server_path(from);
        there == *to || self.crosses(&there, to)
    }

    /// Whether one of the files has the text that another one with other readers had.
    fn has_traded_text(&mut self, batch: &[SyncPath]) -> Result<bool> {
        if !self.has_rules()? {
            return Ok(false);
        }
        let now: Vec<_> = batch
            .iter()
            .filter(|path| self.store.file(path).is_some_and(FileRecord::is_certain))
            .filter_map(|path| Some((path, self.text_here(path)?)))
            .filter(|(path, text)| self.old_text(path) != Some(*text))
            .collect();
        Ok(!now.is_empty()
            && self.store.todos().keys().any(|from| {
                let old = self.old_text(from);
                now.iter()
                    .any(|(to, text)| Some(*text) == old && self.has_traded(from, to))
            }))
    }

    /// While the app was closed, or before a crash, only the texts tell that files traded places.
    fn find_trades(&mut self) -> Result<()> {
        let mut now: FxHashMap<SyncPath, ContentHash> = FxHashMap::default();
        let mut origins: FxHashMap<ContentHash, Vec<SyncPath>> = FxHashMap::default();
        for path in self.store.todos().keys() {
            if self.waits_for_note(path).is_some() {
                continue;
            }
            let (text, old) = (self.text_here(path), self.old_text(path));
            if text.is_some() && text == old {
                continue;
            }
            if let Some(text) = text {
                now.insert(path.clone(), text);
            }
            let record = self.store.file(path);
            if let Some(old) = old
                && record.is_some_and(|record| record.is_certain() && record.version.is_some())
            {
                origins.entry(old).or_default().push(path.clone());
            }
        }
        let mut came: FxHashMap<SyncPath, SyncPath> = FxHashMap::default();
        let mut left: FxHashSet<SyncPath> = FxHashSet::default();
        let mut arrivals: Vec<_> = now.iter().collect();
        arrivals.sort_unstable();
        for (to, text) in arrivals {
            let mut free: Vec<_> = origins
                .get(text)
                .into_iter()
                .flatten()
                .filter(|from| !left.contains(*from))
                .collect();
            free.sort_unstable();
            if let Some(from) = free.first() {
                left.insert((*from).clone());
                came.insert(to.clone(), (*from).clone());
            }
        }
        self.take_trades(came, &now)
    }

    /// Lets the records follow the files that traded places. A file that only took the place of
    /// another one, whose text is nowhere now, did not trade.
    fn take_trades(
        &mut self,
        mut came: FxHashMap<SyncPath, SyncPath>,
        now: &FxHashMap<SyncPath, ContentHash>,
    ) -> Result<()> {
        let left: FxHashSet<_> = came.values().cloned().collect();
        let mut starts: Vec<_> = came
            .keys()
            .filter(|to| !left.contains(*to))
            .cloned()
            .collect();
        starts.sort_unstable();
        for start in starts {
            let mut chain = vec![start.clone()];
            while let Some(from) = chain.last().and_then(|at| came.get(at)) {
                chain.push(from.clone());
            }
            if self.store.file(&start).is_none() {
                continue;
            }
            match chain.last() {
                // Someone also changed this one, so its text is new, and only its place is left.
                Some(end) if now.contains_key(end) => {
                    came.insert(end.clone(), start);
                }
                _ => {
                    for path in &chain {
                        came.remove(path);
                    }
                }
            }
        }
        let is_trade = came
            .iter()
            .any(|(to, from)| self.store.file(to).is_some() && self.has_traded(from, to));
        if !is_trade {
            return Ok(());
        }
        let mut changes: Vec<_> = came
            .values()
            .filter(|from| !came.contains_key(*from))
            .map(|from| (from.clone(), None))
            .collect();
        for (to, from) in &came {
            let server_path = self.server_path(from);
            let record = self.store.file(from).map(|record| FileRecord {
                moved_from: (server_path != *to).then_some(server_path),
                seen: None,
                ..record.clone()
            });
            changes.push((to.clone(), record));
        }
        self.store.exchange_files(changes)
    }

    fn has_rules(&mut self) -> Result<bool> {
        self.access()?;
        Ok(self.known_paths().next().is_some())
    }

    /// The paths of the rules that this person knows of.
    fn known_paths(&self) -> impl Iterator<Item = &str> {
        let own = match &self.access {
            Some(Access::Limited { rules, .. }) => rules.as_slice(),
            Some(Access::Full) | None => &[],
        };
        let own = own.iter().map(|rule| rule.path.as_str());
        let all = self.overview.iter().flat_map(|overview| {
            let rules = overview.rules.items.iter();
            rules.map(|rule| rule.path.as_str())
        });
        own.chain(all)
    }

    /// Whether a rule holds for only one of two paths.
    fn crosses(&self, from: &SyncPath, to: &SyncPath) -> bool {
        self.known_paths()
            .any(|rule| covers(rule, from) != covers(rule, to))
    }

    fn leaves(&self, from: &SyncPath, to: &SyncPath) -> bool {
        self.known_paths()
            .any(|rule| covers(rule, from) && !covers(rule, to))
    }

    /// Whether the comments of a note have a rule like the note itself.
    fn has_twin(&self, note: &SyncPath) -> bool {
        self.nearest_path(note).is_some_and(|rule| {
            let twin = PathRule::none(rule).for_comments();
            self.known_paths().any(|known| known == twin.path)
        })
    }

    /// Why the comments of a note cannot be sent: more people than its readers would get them.
    pub(crate) fn opens_comments(&mut self, path: &SyncPath) -> Result<Option<Outcome>> {
        let Some(note) = note_of(path) else {
            return Ok(None);
        };
        self.recent_access()?;
        let is_open = self.nearest_path(&note).is_some() && !self.has_twin(&note);
        Ok(is_open.then(|| Outcome::Later(COMMENTS_OPEN.into())))
    }

    fn nearest_path(&self, path: &SyncPath) -> Option<&str> {
        let rules = self.known_paths().filter(|rule| covers(rule, path));
        rules.max_by_key(|rule| rule.len())
    }

    /// Whether more people read the server's file `from` once it has the path `to`. Who does not
    /// manage the vault cannot tell who reads there, so any other rule counts.
    pub(crate) fn would_open(&self, from: &SyncPath, to: &SyncPath) -> bool {
        if self.known_paths().any(|rule| rule == from.as_str()) {
            return false;
        }
        let Some(overview) = &self.overview else {
            return true;
        };
        if !overview.role.is_manager() {
            // Comments only come after their note, and it was decided about that one.
            if note_of(to).is_some_and(|note| self.has_twin(&note)) {
                return false;
            }
            let before = self.store.holds().get(from).map(String::as_str);
            let nearest = before.or_else(|| self.nearest_path(from));
            return nearest.is_some_and(|rule| !rule.is_empty())
                && nearest != self.nearest_path(to)
                && !self.is_closed_since(to);
        }
        has_more_readers(overview, from, to)
    }

    /// Whether a new rule holds for the place of a trade that waits, because someone who manages
    /// the vault restricted it.
    fn is_closed_since(&self, path: &SyncPath) -> bool {
        let now = self.nearest_path(path);
        let before = self.store.holds().get(path);
        now.is_some_and(|now| before.is_some_and(|before| before != now))
    }

    /// Writes down which rules hold where a trade waits.
    fn remember_places(&mut self, circle: &[Step]) -> Result<()> {
        for step in circle {
            if !self.store.holds().contains_key(&step.to) {
                let rule = self.nearest_path(&step.to).unwrap_or_default().to_owned();
                self.store.hold_trade(&step.to, &rule)?;
            }
        }
        Ok(())
    }

    pub(crate) fn leaves_rule(&self, path: &SyncPath) -> bool {
        let from = self
            .store
            .file(path)
            .and_then(|record| record.moved_from.as_ref());
        from.is_some_and(|from| self.leaves(from, path))
    }

    /// Comments go where their note goes, so they wait until the server has its new name.
    pub(crate) fn waits_for_note(&self, path: &SyncPath) -> Option<Outcome> {
        let note = note_of(path)?;
        if let Some(outcome) = self.waits_for_trade(&note) {
            return Some(outcome);
        }
        let moving = match self.store.file(&note) {
            Some(record) if record.moved_from.is_some() => note,
            _ => self.store.leaving(&note)?.clone(),
        };
        let todo = self.store.todos().get(&moving);
        Some(match todo.and_then(|todo| todo.reason.as_ref()) {
            Some(_) => Outcome::Later(NOTE_WAITS.into()),
            None => Outcome::Again,
        })
    }

    /// Comments of notes that traded names only trade together, after the server has the names of
    /// all these notes.
    fn waits_for_trade(&self, note: &SyncPath) -> Option<Outcome> {
        self.store.unsent_renames().find_map(|to| {
            let from = self.store.file(to)?.moved_from.as_ref()?;
            let origin = origin_of_way(from).filter(|_| note_of(to).is_none())?;
            let todo = self.store.todos().get(to);
            match todo.and_then(|todo| todo.reason.as_ref()) {
                None => Some(Outcome::Again),
                Some(_) if *note == origin || note == to => Some(Outcome::Later(NOTE_WAITS.into())),
                Some(_) => None,
            }
        })
    }

    pub(crate) fn is_put_off_with_note(&self, path: &SyncPath) -> bool {
        let todo = self.store.todos().get(path);
        todo.is_some_and(|todo| todo.reason.is_some()) && self.waits_for_note(path).is_some()
    }

    /// Makes the names of one circle ready to be sent. Otherwise returns why it has to wait.
    fn settle_trade(&mut self, circle: &[Step]) -> Result<Option<Outcome>> {
        self.recent_access()?;
        if !circle.iter().any(|step| self.crosses(&step.from, &step.to)) {
            self.exchange(circle, false)?;
            return Ok(None);
        }
        if self.is_traded_there(circle)? {
            self.exchange(circle, true)?;
            return Ok(None);
        }
        let mut ways = Vec::new();
        for step in circle {
            let is_open = self.would_open(&step.from, &step.to);
            if is_open {
                let overview = self.overview.clone();
                let Some(overview) = overview.filter(|overview| overview.role.is_manager()) else {
                    self.remember_places(circle)?;
                    self.hold(circle)?;
                    return Ok(Some(Outcome::Later(OPENS.into())));
                };
                if !self.close_folder(step, &overview)? || self.would_open(&step.from, &step.to) {
                    let (from, to) = (notes_place(&step.from), notes_place(&step.to));
                    ways.push((step, Some(closing_entries(&overview, &from, &to))));
                    continue;
                }
            }
            if self.leaves(&step.from, &step.to) {
                ways.push((step, None));
            }
        }
        if ways.is_empty() {
            ways.extend(circle.first().map(|step| (step, None)));
        }
        let access = self.access()?;
        if !ways.iter().all(|(step, _)| {
            way(&step.from).is_some_and(|way| access.can_write(&way)) && access.can_write(&step.to)
        }) {
            return Ok(Some(Outcome::Later(OPENS.into())));
        }
        for (step, entries) in ways {
            let Some(way) = way(&step.from) else {
                return Ok(Some(Outcome::Later(OPENS.into())));
            };
            if entries.is_some() && note_of(&step.to).is_none() {
                self.tell_closed(step.to.as_str(), None)?;
            }
            let rule = entries.map(|entries| PathRule {
                path: way.to_string(),
                restricted: true,
                entries,
            });
            let detour = Detour {
                from: step.from.clone(),
                rule,
            };
            self.store.plan_detour(&way, &detour)?;
            self.store
                .update_file(&step.to, |record| record.moved_from = Some(way))?;
            self.note(&step.to, true)?;
        }
        self.take_detours()?;
        Ok(None)
    }

    /// Each file keeps its path on the server and gets the text of the other one.
    fn exchange(&mut self, circle: &[Step], is_doubtful: bool) -> Result<()> {
        let mut changes = Vec::new();
        for step in circle {
            let Some(record) = self.store.file(&step.to).cloned() else {
                continue;
            };
            let place = if is_doubtful { &step.to } else { &step.from };
            let record = FileRecord {
                moved_from: None,
                seen: None,
                version: record.version.filter(|_| !is_doubtful),
                is_doubtful: is_doubtful || record.is_doubtful,
                ..record
            };
            changes.push((place.clone(), Some(record)));
        }
        self.store.exchange_files(changes)?;
        for step in circle {
            self.note(&step.to, true)?;
        }
        Ok(())
    }

    /// Whether another device sent the same trade before.
    fn is_traded_there(&self, circle: &[Step]) -> Result<bool> {
        for step in circle {
            let there = self.info(&step.to)?;
            let Some(there) = there.filter(is_live) else {
                return Ok(false);
            };
            if !self.has_come_from(&step.to, &there)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Restricts the folder where most files are part of a trade, like the one that they come from.
    fn close_folder(&mut self, step: &Step, overview: &VaultOverview) -> Result<bool> {
        let (from, to) = (notes_place(&step.from), notes_place(&step.to));
        let mut rules = overview.rules.items.iter();
        let folder = nearest(overview, &from)
            .filter(|rule| rule.restricted)
            .and_then(|rule| Some((rule, new_folder(&rule.path, &from, &to)?)));
        let Some((rule, folder)) = folder.filter(|(_, folder)| self.is_mostly_leaving(folder))
        else {
            return Ok(false);
        };
        let entries = closing_entries(overview, &from, &to);
        let before = rules
            .find(|rule| rule.path == folder)
            .cloned()
            .unwrap_or_else(|| PathRule::none(folder));
        let vault = self.files.vault().clone();
        self.files
            .client()
            .change_path_rule(&vault, folder, |rule| {
                rule.restricted = true;
                rule.entries = entries;
            })?;
        self.forget_access();
        self.access()?;
        let reopen = (!before.restricted && self.is_emptied(&rule.path)).then(|| PathRule {
            path: rule.path.clone(),
            ..before
        });
        self.tell_closed(folder, reopen)?;
        Ok(true)
    }

    /// The files of the server in a folder, and how many of them are elsewhere here.
    fn count_leaving(&self, folder: &str) -> (usize, usize) {
        let files = self.store.files().iter();
        let there = files.filter_map(|(path, record)| {
            let there = record.moved_from.as_ref().unwrap_or(path);
            there.as_str().starts_with(folder).then_some(there != path)
        });
        there.fold((0, 0), |(all, leaving), is_leaving| {
            (all + 1, leaving + usize::from(is_leaving))
        })
    }

    fn is_mostly_leaving(&self, folder: &str) -> bool {
        let (all, leaving) = self.count_leaving(folder);
        leaving * 2 > all
    }

    fn is_emptied(&self, folder: &str) -> bool {
        let (all, leaving) = self.count_leaving(folder);
        all == leaving
    }

    pub(crate) fn tell_closed(&mut self, path: &str, reopen: Option<PathRule>) -> Result<()> {
        self.log(ActivityKind::ClosedTrade, path, "")?;
        self.closed.push(Closed {
            path: path.to_owned(),
            reopen,
        });
        Ok(())
    }

    /// The server leaves the rule of a renamed folder at the old name, so a folder that got this
    /// name is restricted too.
    pub(crate) fn tell_left_rules(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        let overview = self.overview.as_ref();
        if note_of(to).is_some() || !overview.is_some_and(|overview| overview.role.is_manager()) {
            return Ok(());
        }
        if self.would_open(to, from) {
            self.arrived.insert(to.clone());
        }
        let left: Vec<_> = self
            .carried
            .iter()
            .map(|(old, _)| old)
            .filter(|old| !self.closed.iter().any(|closed| closed.path == **old))
            .filter(|old| !old.starts_with(".pitaya/") && self.has_only_arrivals(old))
            .cloned()
            .collect();
        for folder in left {
            self.tell_closed(&folder, Some(PathRule::none(folder.clone())))?;
        }
        Ok(())
    }

    fn has_only_arrivals(&self, folder: &str) -> bool {
        let is_in = |path: &SyncPath| path.as_str().starts_with(folder);
        let mut arrivals = 0;
        for (path, record) in self.store.files() {
            let is_from_here = record.moved_from.as_ref().is_some_and(is_in);
            match (is_in(path), &record.moved_from) {
                (true, None) if self.arrived.contains(path) => arrivals += 1,
                (true, Some(_)) if !is_from_here => {}
                (true, _) => return false,
                (false, _) if is_from_here => return false,
                (false, _) => {}
            }
        }
        arrivals > 0
    }

    fn hold(&mut self, circle: &[Step]) -> Result<()> {
        for step in circle {
            if !self.would_open(&step.from, &step.to) || note_of(&step.to).is_some() {
                continue;
            }
            let rule = self.nearest_path(&step.from);
            let folders = rule
                .and_then(|rule| Some((rule, new_folder(rule, &step.from, &step.to)?)))
                .filter(|(_, folder)| self.is_mostly_leaving(folder));
            let held = match folders {
                Some((rule, folder)) => Held {
                    from: rule.to_owned(),
                    to: folder.to_owned(),
                    is_whole: circle.len() == 2 && self.is_emptied(rule) && self.is_emptied(folder),
                },
                None => Held {
                    from: step.from.to_string(),
                    to: step.to.to_string(),
                    is_whole: circle.len() == 2,
                },
            };
            if !self.held.contains(&held) {
                self.held.push(held);
            }
        }
        Ok(())
    }

    /// Whether a file goes along with a folder whose trade waits, or its comments would be open to
    /// more people than the note.
    pub(crate) fn must_stay(&mut self, from: &SyncPath, to: &SyncPath) -> Result<Option<Outcome>> {
        let is_held = self.held.iter().any(|held| {
            held.from.ends_with('/')
                && covers(&held.from, &notes_place(from))
                && covers(&held.to, &notes_place(to))
        });
        if is_held {
            return Ok(Some(Outcome::Later(OPENS.into())));
        }
        let Some(note) = note_of(to) else {
            return Ok(None);
        };
        self.recent_access()?;
        let Some(rule) = self.nearest_path(&note).map(str::to_owned) else {
            return Ok(None);
        };
        if self.has_twin(&note) || !self.crosses(from, to) || !self.opens_versions(from, to)? {
            return Ok(None);
        }
        let overview = self.overview.clone();
        let Some(overview) = overview.filter(|overview| overview.role.is_manager()) else {
            return Ok(Some(Outcome::Later(COMMENTS_OPEN.into())));
        };
        let mut rules = overview.rules.items.iter();
        if let Some(rule) = rules.find(|known| known.path == rule && known.restricted) {
            let twin = rule.for_comments();
            self.files.client().put_rule(self.files.vault(), &twin)?;
            self.forget_access();
        }
        Ok(None)
    }

    /// Frees the paths of files that traded places. A crash in between leaves the plan, and this
    /// goes on from there.
    pub(crate) fn take_detours(&mut self) -> Result<()> {
        for (way, detour) in self.store.detours().clone() {
            self.check_halt()?;
            let Some(path) = self.store.leaving(&way).cloned() else {
                self.store.forget_detour(&way)?;
                continue;
            };
            if self.is_traded_there(&[Step {
                to: path.clone(),
                from: detour.from.clone(),
            }])? {
                self.store.update_file(&path, |record| {
                    record.moved_from = None;
                    record.version = None;
                    record.is_doubtful = true;
                })?;
                self.note(&path, true)?;
                self.store.forget_detour(&way)?;
                continue;
            }
            if let Err(error) = self.take_detour(&way, &detour) {
                let outcome = match error {
                    crate::Error::Server(error) => self.outcome_of(error)?,
                    error => return Err(error),
                };
                self.finish(&path, outcome)?;
                continue;
            }
            self.store.forget_detour(&way)?;
        }
        Ok(())
    }

    fn take_detour(&mut self, way: &SyncPath, detour: &Detour) -> Result<()> {
        if !self.info(way)?.is_some_and(|file| is_live(&file)) {
            self.files.rename(&detour.from, way, None)?;
            self.forget_access();
        }
        if let Some(rule) = &detour.rule {
            self.files.client().put_rule(self.files.vault(), rule)?;
            self.forget_access();
        }
        Ok(())
    }
}
