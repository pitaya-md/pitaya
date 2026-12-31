use std::time::SystemTime;

use jiff::Timestamp;
use serde_json::json;
use sync_client::Method;

use crate::{
    Answer, Asked,
    shares::seconds,
    state::{File, State, Vault, Version},
};

/// Small, so that tests need more than one step.
const FILES_AT_ONCE: usize = 2;

impl File {
    /// Whether nothing is left of a deleted file.
    pub fn is_purged(&self) -> bool {
        self.versions.last().is_some_and(|last| last.is_purged)
    }

    /// The versions that a cleanup up to a moment takes.
    fn old(&mut self, before: SystemTime) -> impl Iterator<Item = &mut Version> {
        let counts = |version: &&Version| version.at <= before;
        let kept = self.versions.iter().filter(counts);
        let kept = kept.map(|version| version.number).max().unwrap_or(0);
        let is_deleted = self.deleted;
        let is_hidden = self.is_moved;
        self.versions.iter_mut().filter(move |version| {
            let is_old = version.number < kept || (is_deleted && version.number == kept);
            is_old && !is_hidden && !version.is_purged
        })
    }
}

impl Vault {
    pub fn history_route(&mut self, asked: &Asked, rest: &[&str], now: SystemTime) -> Answer {
        match (asked.method, rest) {
            (Method::Get, ["usage"]) => {
                let (mut versions, mut files) = ((0, 0), (0, 0));
                for file in self.files.values_mut() {
                    let is_deleted = file.deleted;
                    let old: Vec<_> = file.old(now).map(|version| version.body.len()).collect();
                    let bytes: usize = old.iter().sum();
                    if is_deleted {
                        files.0 += usize::from(!old.is_empty());
                        files.1 += bytes;
                    } else {
                        versions.0 += old.len();
                        versions.1 += bytes;
                    }
                }
                Answer::json(&json!({
                    "old_versions": { "count": versions.0, "bytes": versions.1 },
                    "deleted_files": { "count": files.0, "bytes": files.1 },
                    "reclaimable_bytes": versions.1 + files.1,
                    "as_of": seconds(now),
                }))
            }
            (Method::Post, ["purge"]) => {
                let before = asked.body()["before"].as_str().map(str::parse::<Timestamp>);
                let Some(Ok(before)) = before else {
                    return Answer::error(400, "bad_request");
                };
                let (freed, has_more) = self.clean_history(before.into(), FILES_AT_ONCE);
                Answer::json(&json!({ "freed_bytes": freed, "has_more": has_more }))
            }
            _ => Answer::error(404, "not_found"),
        }
    }

    fn clean_history(&mut self, before: SystemTime, most: usize) -> (usize, bool) {
        let files = self.files.values_mut();
        let mut files = files.filter_map(|file| {
            let mut old = file.old(before).peekable();
            old.peek().is_some().then_some(old)
        });
        let mut freed = 0;
        for version in files.by_ref().take(most).flatten() {
            freed += version.body.len();
            version.body.clear();
            version.is_purged = true;
        }
        (freed, files.next().is_some())
    }
}

impl State {
    pub fn clean_all_history(&mut self) {
        let now = self.clock.now();
        for vault in self.vaults.values_mut() {
            vault.clean_history(now, usize::MAX);
        }
    }
}
