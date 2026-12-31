//! The restrictions of single files. The server drops the one of a file with the file, and then
//! everyone in the vault can read its earlier versions. So whoever manages the vault puts it back.

use std::mem;

use sync::{PathRule, Principal, SyncPath, missing_comment_rules, wire::VaultOverview};

use crate::{ActivityKind, Engine, erase::is_live, error::Result, store::Mark};

/// The rule without the members and groups that the vault no longer has. The server refuses those.
pub(crate) fn without_strangers(rule: &PathRule, overview: &VaultOverview) -> PathRule {
    let mut rule = rule.clone();
    rule.entries.retain(|entry| match &entry.principal {
        Principal::User(user) => {
            let mut members = overview.members.items.iter();
            members.any(|member| member.user_id == *user)
        }
        Principal::Group(id) => overview.groups.items.iter().any(|group| group.id == *id),
    });
    rule
}

impl Engine {
    /// Compares the restrictions of files with the ones that were known, and puts back those that
    /// went with a deleted file. That happens once: who removes such a restriction afterwards does
    /// it on purpose.
    pub(crate) fn follow_note_rules(&mut self, overview: &mut VaultOverview) -> Result<()> {
        if !overview.role.is_manager() {
            for path in self.known_rules() {
                self.store.forget_rule(&path)?;
            }
            return Ok(());
        }
        for path in self.known_rules() {
            let is_same = |other: &str| other.is_empty() || other == path.as_str();
            let mut there = overview.rules.items.iter().map(|rule| rule.path.as_str());
            let mut unread = overview.rules.rejected.iter();
            if !there.any(is_same) && !unread.any(|rejected| is_same(&rejected.key)) {
                self.restrict_again(&path, overview)?;
            }
        }
        for rule in overview.rules.items.iter().filter(|rule| rule.restricted) {
            let Ok(path) = rule.path.parse::<SyncPath>() else {
                continue;
            };
            if self.store.file(&path).is_none() {
                self.store.forget_rule(&path)?;
                self.store.unmark(&path, Mark::Unrestricted)?;
                continue;
            }
            // The record of a deleted file stays for some steps.
            if self.store.has_mark(&path, Mark::Unrestricted)? && !self.is_there(&path) {
                self.store.forget_rule(&path)?;
                continue;
            }
            self.store.set_rule(&path, rule.clone())?;
            self.store.unmark(&path, Mark::Unrestricted)?;
        }
        Ok(())
    }

    /// Writes down the restriction of a file that is about to be deleted on the server, so that a
    /// crash right after that does not leave its versions open.
    pub(crate) fn remember_rule(&mut self, path: &SyncPath) -> Result<()> {
        self.recent_access()?;
        self.expect_rule_to_go(path)
    }

    /// Notes that the restriction of a deleted file went with it, as far as this device knew one.
    pub(crate) fn expect_rule_to_go(&mut self, path: &SyncPath) -> Result<()> {
        let managed = self.overview.as_ref();
        let managed = managed.filter(|overview| overview.role.is_manager());
        let rule = managed.and_then(|overview| {
            let mut rules = overview.rules.items.iter();
            rules.find(|rule| rule.restricted && rule.path == path.as_str())
        });
        if let Some(rule) = rule.cloned() {
            self.store.set_rule(path, rule)?;
        }
        if self.store.rules().contains_key(path) {
            self.store.mark(path, Mark::Unrestricted)?;
        }
        Ok(())
    }

    /// Gives the comments of notes the rules of their notes. The server takes the rule of a note
    /// along by a rename, but not the one of comments that do not exist yet.
    ///
    /// Someone else can be changing both rules right now. What lets fewer people in is always safe,
    /// and everything else has to be the same the next time too. A rule of comments without one of
    /// a note stays, because it can protect versions of deleted comments.
    pub(crate) fn follow_comment_rules(&mut self, overview: &mut VaultOverview) -> Result<()> {
        if !overview.role.is_manager() {
            return Ok(());
        }
        let before = mem::take(&mut self.opening);
        for expected in missing_comment_rules(&overview.rules) {
            let expected = without_strangers(&expected, overview);
            let mut rules = overview.rules.items.iter();
            let known = rules.position(|rule| rule.path == expected.path);
            let rule = known.map(|index| &overview.rules.items[index]);
            if expected.is_none() || rule.is_some_and(|rule| rule.is_same(&expected)) {
                continue;
            }
            let closes = expected.restricted
                && rule.is_none_or(|rule| !rule.restricted || !expected.opens_more_than(rule));
            if !closes && !before.contains(&expected) {
                self.opening.push(expected);
                continue;
            }
            let client = self.files.client();
            if let Err(error) = client.put_rule(self.files.vault(), &expected) {
                let outcome = self.outcome_of(error)?;
                log::warn!("the comments of a note have another rule for now: {outcome:?}");
                continue;
            }
            match known {
                Some(index) => overview.rules.items[index] = expected,
                None => overview.rules.items.push(expected),
            }
        }
        Ok(())
    }

    fn is_there(&self, path: &SyncPath) -> bool {
        let file = self.info(path);
        file.is_ok_and(|file| file.as_ref().is_some_and(is_live))
    }

    fn known_rules(&self) -> Vec<SyncPath> {
        self.store.rules().keys().cloned().collect()
    }

    fn restrict_again(&mut self, path: &SyncPath, overview: &mut VaultOverview) -> Result<()> {
        let Some(rule) = self.store.rules().get(path) else {
            return Ok(());
        };
        if self.store.has_mark(path, Mark::Erase)? {
            return self.store.forget_rule(path);
        }
        let rule = without_strangers(rule, overview);
        match self.close_versions(path, &rule) {
            Ok(true) => {
                overview.rules.items.push(rule);
                self.log(ActivityKind::Closed, path.as_str(), "")?;
            }
            Ok(false) => {
                let was_deleted = self.store.has_mark(path, Mark::Unrestricted)?;
                if was_deleted && self.is_there(path) {
                    self.log(ActivityKind::LeftOpen, path.as_str(), "")?;
                }
            }
            Err(error) => {
                let outcome = self.outcome_of(error)?;
                log::warn!("a deleted file stays open to everyone for now: {outcome:?}");
                return Ok(());
            }
        }
        self.store.forget_rule(path)
    }

    /// Returns `false`, without a change, for a file that exists or that left no versions, such as
    /// one with another name now.
    fn close_versions(&self, path: &SyncPath, rule: &PathRule) -> Result<bool, sync_client::Error> {
        if self.info(path)?.is_some_and(|file| is_live(&file))
            || self.files.history(path)?.is_empty()
        {
            return Ok(false);
        }
        self.files.client().put_rule(self.files.vault(), rule)?;
        Ok(true)
    }
}
