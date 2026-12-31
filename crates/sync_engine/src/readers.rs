//! Tells whether a file that goes to another path takes its versions to people who could not read
//! them before.

use sync::{Access, AccessLevel, PathRule, Principal, Role, SyncPath, UserId, wire::VaultOverview};

use crate::{Engine, error::Result, likeness::covers, local::note_of};

/// Where the server copies the rule of a folder when a file leaves it by a rename.
pub(crate) fn new_folder<'a>(rule: &str, from: &SyncPath, to: &'a SyncPath) -> Option<&'a str> {
    let rest = from.as_str().strip_prefix(rule)?;
    let folder = to.as_str().strip_suffix(rest)?;
    let is_other = !folder.starts_with(rule) && !rule.starts_with(folder);
    (rule.ends_with('/') && folder.ends_with('/') && is_other).then_some(folder)
}

/// What a member may do with a file. The rule nearest to it wins, and one that is not restricted
/// only adds to what the member has anyway.
pub(crate) fn level(
    overview: &VaultOverview,
    rules: &[PathRule],
    (member, role): (&UserId, Role),
    path: &SyncPath,
) -> AccessLevel {
    let base = match Access::for_role(role) {
        Some(Access::Limited { base, .. }) => base,
        Some(Access::Full) | None => return AccessLevel::Edit,
    };
    let is_in = |principal: &Principal| match principal {
        Principal::User(user) => user == member,
        Principal::Group(id) => {
            let mut groups = overview.groups.items.iter().filter(|group| group.id == *id);
            groups.any(|group| group.member_ids.contains(member))
        }
    };
    let mut covering: Vec<_> = rules
        .iter()
        .filter(|rule| covers(&rule.path, path))
        .collect();
    covering.sort_by_key(|rule| rule.path.len());
    covering.into_iter().fold(base, |level, rule| {
        let entries = rule.entries.iter().filter(|entry| is_in(&entry.principal));
        let own = entries.map(|entry| entry.level).max();
        let own = own.unwrap_or(AccessLevel::None);
        if rule.restricted { own } else { own.max(level) }
    })
}

impl Engine {
    /// Whether someone could read the versions of a file only after its rename. In doubt they could.
    pub(crate) fn opens_versions(&mut self, from: &SyncPath, to: &SyncPath) -> Result<bool> {
        self.carrying.clear();
        if self.opens(from, to)? {
            return Ok(true);
        }
        match (note_of(from), note_of(to)) {
            (Some(from), Some(to)) => self.opens(&from, &to),
            _ => Ok(false),
        }
    }

    /// Who does not manage the vault cannot tell who else reads the two places. For them the
    /// nearest rule decides: the file keeps it by a rename when it goes along, and otherwise leaves
    /// its versions behind that rule.
    fn opens(&mut self, from: &SyncPath, to: &SyncPath) -> Result<bool> {
        let leaves = |rule: &str| covers(rule, from) && !covers(rule, to);
        let own = match self.recent_access()? {
            Access::Limited { rules, .. } => rules,
            Access::Full => Vec::new(),
        };
        let Some(overview) = self.overview.clone() else {
            return Ok(true);
        };
        let is_manager = overview.role.is_manager();
        let mut unread = overview.rules.rejected.iter();
        if unread.any(|rejected| leaves(&rejected.key)) {
            return Ok(true);
        }
        let known: Vec<_> = match is_manager {
            true => overview.rules.items.iter().map(|rule| &rule.path).collect(),
            false => own.iter().map(|rule| &rule.path).collect(),
        };
        let left: Vec<_> = known.iter().filter(|rule| leaves(rule)).collect();
        let around = known.iter().filter(|rule| covers(rule, from));
        let nearest = around.max_by_key(|rule| rule.len());
        let opens_inside = |nearest: &String| {
            let mut inside = known.iter().filter(|rule| rule.len() > nearest.len());
            covers(nearest, to) && inside.any(|rule| covers(rule, to))
        };
        if !is_manager && nearest.is_some_and(|nearest| opens_inside(nearest)) {
            return Ok(true);
        }
        let mut rules = overview.rules.items.clone();
        for &&rule in &left {
            if rule == from.as_str() {
                let moved = rules.iter_mut().find(|known| known.path == *rule);
                if let Some(moved) = moved {
                    to.as_str().clone_into(&mut moved.path);
                }
                continue;
            }
            let folder = new_folder(rule, from, to);
            let comes_along = match folder {
                Some(folder) if known.iter().any(|known| *known == folder) => {
                    let pair = (rule.clone(), folder.to_owned());
                    !is_manager && self.carried.contains(&pair)
                }
                Some(folder) if !self.has_files_in(folder, to)? => {
                    self.carrying.push((rule.clone(), folder.to_owned()));
                    true
                }
                Some(_) | None => false,
            };
            if !is_manager && !comes_along && nearest == Some(&rule) {
                return Ok(true);
            }
            let same = rules.iter().find(|known| known.path == *rule).cloned();
            if comes_along && let (Some(rule), Some(folder)) = (same, folder) {
                rules.push(PathRule {
                    path: folder.to_owned(),
                    ..rule
                });
            }
        }
        if left.is_empty() || !is_manager {
            return Ok(false);
        }
        if !overview.members.rejected.is_empty() || !overview.groups.rejected.is_empty() {
            return Ok(true);
        }
        let mut members = overview.members.items.iter();
        Ok(members.any(|member| {
            let member = (&member.user_id, member.role);
            level(&overview, &rules, member, to) >= AccessLevel::View
                && level(&overview, &overview.rules.items, member, from) < AccessLevel::View
        }))
    }

    /// Whether the server has a file in the folder, apart from `except`. It keeps the rule of
    /// another folder away from there.
    pub(crate) fn has_files_in(&self, folder: &str, except: &SyncPath) -> Result<bool> {
        let is_in = |path: &SyncPath| path != except && path.as_str().starts_with(folder);
        let mut files = self.store.files().iter();
        if files.any(|(path, record)| {
            record.version.is_some() && is_in(record.moved_from.as_ref().unwrap_or(path))
        }) {
            return Ok(true);
        }
        let there = self.files.list()?.files;
        let is_unread = |key: &str| key.is_empty() || key.starts_with(folder);
        Ok(there
            .items
            .iter()
            .any(|file| !file.deleted && is_in(&file.path))
            || there
                .rejected
                .iter()
                .any(|rejected| is_unread(&rejected.key)))
    }
}
