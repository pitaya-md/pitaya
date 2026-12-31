use parking_lot::{Condvar, Mutex};
use rustc_hash::FxHashMap;

use crate::path::PathKey;

/// Serializes work per path. An operation owns its paths exclusively and shares their ancestors, so
/// notes change in parallel while a folder waits for the work inside it.
#[derive(Default)]
pub(crate) struct PathLocks {
    held: Mutex<FxHashMap<PathKey, Hold>>,
    released: Condvar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    Shared(usize),
    Exclusive,
}

pub(crate) struct PathGuard<'a> {
    locks: &'a PathLocks,
    claims: FxHashMap<PathKey, Hold>,
}

impl PathLocks {
    /// Claims every path in one step, so two operations never wait for each other.
    pub fn acquire(&self, paths: impl IntoIterator<Item = PathKey>) -> PathGuard<'_> {
        let mut claims = FxHashMap::default();
        for path in paths {
            for ancestor in path.ancestors() {
                claims.entry(ancestor).or_insert(Hold::Shared(1));
            }
            claims.insert(path, Hold::Exclusive);
        }

        let mut held = self.held.lock();
        while claims.iter().any(|(path, claim)| {
            held.get(path)
                .is_some_and(|hold| *hold == Hold::Exclusive || *claim == Hold::Exclusive)
        }) {
            self.released.wait(&mut held);
        }
        for (path, claim) in &claims {
            held.entry(path.clone())
                .and_modify(|hold| {
                    if let Hold::Shared(holders) = hold {
                        *holders += 1;
                    }
                })
                .or_insert(*claim);
        }
        drop(held);
        PathGuard {
            locks: self,
            claims,
        }
    }
}

impl Drop for PathGuard<'_> {
    fn drop(&mut self) {
        let mut held = self.locks.held.lock();
        for path in self.claims.keys() {
            match held.get_mut(path) {
                Some(Hold::Shared(holders)) if *holders > 1 => *holders -= 1,
                _ => {
                    held.remove(path);
                }
            }
        }
        drop(held);
        self.locks.released.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread, time::Duration};

    use super::*;
    use crate::path::{CaseRule, VaultPath};

    fn key(path: &str) -> PathKey {
        CaseRule::Insensitive.key(&VaultPath::parse(path).unwrap())
    }

    fn waits_for_note(locks: &PathLocks, path: &str) {
        thread::scope(|scope| {
            let (acquired, waiting) = mpsc::channel();
            let guard = locks.acquire([key("a/b.md")]);
            scope.spawn(move || {
                let _guard = locks.acquire([key(path)]);
                acquired.send(()).unwrap();
            });
            assert!(waiting.recv_timeout(Duration::from_millis(50)).is_err());
            drop(guard);
            waiting.recv().unwrap();
        });
    }

    #[test]
    fn a_path_excludes_itself_and_its_folders_only() {
        let locks = PathLocks::default();
        waits_for_note(&locks, "a/b.md");
        waits_for_note(&locks, "A/B.md");
        waits_for_note(&locks, "a");

        let note = locks.acquire([key("a/b.md")]);
        drop(locks.acquire([key("a/c.md"), key("b.md")]));
        drop(note);
        assert!(locks.held.lock().is_empty());
    }

    #[test]
    fn one_operation_may_claim_a_folder_and_its_content() {
        let locks = PathLocks::default();
        drop(locks.acquire([key("a/b"), key("a"), key("a/b/c")]));
        assert!(locks.held.lock().is_empty());
    }
}
