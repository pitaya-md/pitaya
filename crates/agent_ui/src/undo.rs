//! Takes back what an agent on another machine did in the notes of an open vault. It writes on this
//! computer, like a person would, and sync brings the result to the server.

use std::{collections::HashMap, fmt, sync::Arc, time::Duration};

use gpui::{App, AppContext, AsyncApp, Entity};
use language::tr;
use live_index::LiveIndex;
use markdown::{Patch, Replacement};
use note_edit::{EditError, edit_note};
use notes_index::{Move, Snapshot, in_parallel};
use sync::{ContentHash, SyncPath};
use sync_client::{AgentChangedNote, Error as ServerError, RunStart, VaultFiles};
use sync_engine::{Run, ServerHistory, Undone, undo_runs};
use sync_ui::VaultSync;
use vault::{Vault, VaultPath};
use workspace::OpenVault;

use crate::agent_memory::sentence;

/// How long a note may take to arrive on this computer before it is left as it is.
const ARRIVALS: u32 = 40;
const ARRIVAL: Duration = Duration::from_millis(250);

/// Why a note is left to the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    SameLines,
    /// The agent created the note, and somebody else wrote in it.
    WroteToo,
    VersionsGone,
    /// Another note is where the agent took this one from. Its text can be undone all the same.
    PlaceTaken {
        is_text_undone: bool,
    },
    /// Another note is where the agent deleted this one.
    NotRestored,
    Arriving,
    Failed(String),
}

impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::SameLines => tr!("Someone changed the same lines since then"),
            Self::WroteToo => tr!("Someone else wrote in this note too"),
            Self::VersionsGone => tr!("Some of its versions are gone from the server"),
            Self::PlaceTaken {
                is_text_undone: true,
            } => tr!("Its text is undone. Another note has its old place"),
            Self::PlaceTaken { .. } => tr!("Another note has its old place"),
            Self::NotRestored => tr!("It is not back, because another note has its place"),
            Self::Arriving => tr!("It is still syncing. Try again in a moment"),
            Self::Failed(problem) => return f.write_str(problem),
        };
        text.fmt(f)
    }
}

/// A note in which something of the agent is left.
#[derive(Clone, Debug)]
pub(crate) struct Changed {
    pub note: AgentChangedNote,
    pub path: VaultPath,
    pub left: Option<Left>,
}

/// What became of a note.
#[derive(Clone, Debug)]
pub(crate) struct Outcome {
    /// Where it was when the undo began.
    pub was: SyncPath,
    pub path: VaultPath,
    pub left: Option<Left>,
}

/// What happens to the text of a note.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Done {
    Same,
    Changed,
    Gone,
}

/// The vault on both sides, for one access.
#[derive(Clone)]
pub(crate) struct AgentWork {
    pub open: Entity<OpenVault>,
    pub sync: Entity<VaultSync>,
    pub files: VaultFiles,
    pub access: String,
}

/// A note as the server has it, with all that the undo needs to know.
struct Work {
    note: AgentChangedNote,
    path: VaultPath,
    /// Nothing when a person has to look at the note.
    runs: Option<Vec<Run>>,
    /// The newest text on the server.
    newest: Option<ContentHash>,
    left: Option<Left>,
}

/// Whether nobody but the agent wrote in a note that it created.
fn is_own(note: &AgentChangedNote) -> bool {
    matches!(&*note.runs, [run] if run.start == RunStart::Created)
}

/// Whether something of the agent can be there. What a person deleted stays deleted.
fn concerns(note: &AgentChangedNote) -> bool {
    !note.is_deleted || (note.is_deleted_by_agent && !is_own(note))
}

fn text(bytes: &[u8]) -> Option<String> {
    Some(str::from_utf8(bytes).ok()?.replace("\r\n", "\n"))
}

fn failed(error: &impl fmt::Display) -> Left {
    Left::Failed(sentence(error).to_string())
}

/// The runs as the note would have them now, while `moves` are not taken back.
fn follow(runs: &[Run], path: &VaultPath, moves: &[Move], notes: &Snapshot) -> Option<Vec<Run>> {
    let follow = |bytes: &[u8]| {
        let text = text(bytes)?;
        Some(match moves {
            [] => text.into_bytes(),
            moves => notes.follow_moves(moves, path, &text).into_bytes(),
        })
    };
    let runs = runs.iter().map(|run| {
        Some(Run {
            before: match &run.before {
                Some(before) => Some(follow(before)?),
                None => None,
            },
            last: follow(&run.last)?,
        })
    });
    runs.collect()
}

fn by_hand(runs: &[Run]) -> Left {
    match runs.iter().any(|run| run.before.is_none()) {
        true => Left::WroteToo,
        false => Left::SameLines,
    }
}

impl Work {
    fn read(note: AgentChangedNote, files: &VaultFiles) -> Option<Self> {
        let path = VaultPath::parse(note.path.as_str()).ok()?;
        let read = || -> Result<_, ServerError> {
            let runs = ServerHistory::new(files.clone()).agent_runs(&note)?;
            let newest = match note.is_deleted {
                true => None,
                false => files.info(&note.path)?.and_then(|file| file.checksum),
            };
            Ok((runs, newest))
        };
        let (runs, newest, left) = match read() {
            Ok((Some(runs), newest)) => (Some(runs), newest, None),
            Ok((None, newest)) => (None, newest, Some(Left::VersionsGone)),
            Err(error) => (None, None, Some(failed(&error))),
        };
        Some(Self {
            note,
            path,
            runs,
            newest,
            left,
        })
    }

    /// Where the agent took the note from, unless the note goes away anyway.
    fn moved(&self) -> Option<Move> {
        let from = self
            .note
            .moved_from
            .as_ref()
            .filter(|_| !is_own(&self.note));
        Some(Move {
            from: VaultPath::parse(from?.as_str()).ok()?,
            to: self.path.clone(),
        })
    }

    /// What the undo would do to the text that the note has on this computer.
    fn undone(&self, moves: &[Move], notes: &Snapshot, vault: &Vault) -> Result<Undone, Left> {
        let Some(runs) = &self.runs else {
            return Err(self.left.clone().unwrap_or(Left::VersionsGone));
        };
        let runs = follow(runs, &self.path, moves, notes).ok_or(Left::VersionsGone)?;
        let now = vault.read(&self.path).map_err(|error| failed(&error))?;
        let now = text(now.text.as_bytes()).unwrap_or_default();
        match undo_runs(&self.note.path, now.as_bytes(), &runs) {
            Undone::ByHand => Err(by_hand(&runs)),
            undone => Ok(undone),
        }
    }
}

fn all_moves(works: &[Work]) -> Vec<Move> {
    works.iter().filter_map(Work::moved).collect()
}

impl AgentWork {
    /// Nothing while sync does not run here.
    pub fn of(sync: &Entity<VaultSync>, access: String, cx: &App) -> Option<Self> {
        let state = sync.read(cx);
        Some(Self {
            open: state.open_vault()?,
            files: state.files()?,
            sync: sync.clone(),
            access,
        })
    }

    async fn works(&self, cx: &AsyncApp) -> Result<Vec<Work>, String> {
        let (files, access) = (self.files.clone(), self.access.clone());
        let read = move || {
            let mut notes = ServerHistory::new(files.clone()).agent_changes(&access)?;
            notes.retain(concerns);
            let works = in_parallel(&notes, |note| Work::read(note.clone(), &files));
            Ok(works.into_iter().flatten().collect())
        };
        let works = cx.background_spawn(async move { read() }).await;
        works.map_err(|error: ServerError| match error {
            error if error.is_unknown_request() => {
                tr!("This server cannot list what an agent changed.").to_string()
            }
            error => {
                log::error!("the changes of an agent cannot be listed: {error}");
                sentence(&error).to_string()
            }
        })
    }

    async fn notes(&self, cx: &mut AsyncApp) -> Result<Snapshot, String> {
        let index = cx.update(|cx| LiveIndex::of(&self.open, cx));
        let settled = index.update(cx, |index, _| index.settled());
        settled.await.map_err(|error| sentence(&error).to_string())
    }

    fn vault(&self, cx: &AsyncApp) -> Vault {
        self.open.read_with(cx, |open, _| open.vault().clone())
    }

    /// The notes in which something of the agent is left, the latest first.
    pub async fn look(&self, cx: &mut AsyncApp) -> Result<Vec<Changed>, String> {
        let works = self.works(cx).await?;
        let (notes, vault) = (self.notes(cx).await?, self.vault(cx));
        let look = move || {
            let moves = all_moves(&works);
            let changed = works.into_iter().filter_map(|work| {
                let is_there = work.note.is_deleted || work.moved().is_some();
                let left = match work.note.is_deleted {
                    true => None,
                    false => match work.undone(&moves, &notes, &vault) {
                        Ok(Undone::Same) if !is_there => return None,
                        undone => undone.err(),
                    },
                };
                Some(Changed {
                    note: work.note,
                    path: work.path,
                    left,
                })
            });
            changed.collect()
        };
        Ok(cx.background_spawn(async move { look() }).await)
    }

    /// Takes back what the agent did in `chosen`. It reads everything again, because the notes may
    /// have changed since the person saw the list.
    pub async fn undo(
        &self,
        chosen: Vec<SyncPath>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<Outcome>, String> {
        let mut works = self.works(cx).await?;
        self.wait_for(&mut works, &chosen, cx).await;
        let is_chosen = |work: &Work| chosen.contains(&work.note.path);
        for work in works.iter_mut().filter(|work| is_chosen(work)) {
            if work.note.is_deleted {
                self.restore(work, cx).await;
            }
        }
        let notes = self.notes(cx).await?;
        let mut moves = all_moves(&works);
        let vault = self.vault(cx);
        for work in works.iter_mut().filter(|work| is_chosen(work)) {
            if work.left.is_none() {
                work.left = work.undone(&moves, &notes, &vault).err();
            }
        }
        self.move_back(&mut works, &chosen, &mut moves, cx).await;

        let notes = Arc::new(self.notes(cx).await?);
        let moves: Arc<[Move]> = moves.into();
        let mut outcomes = Vec::new();
        for work in works.into_iter().filter(is_chosen) {
            let left = match &work.left {
                None => self.undo_text(&work, &moves, &notes, cx).await.err(),
                Some(Left::PlaceTaken { .. }) => {
                    let undone = self.undo_text(&work, &moves, &notes, cx).await;
                    Some(match undone {
                        Ok(is_text_undone) => Left::PlaceTaken { is_text_undone },
                        Err(left) => left,
                    })
                }
                left => left.clone(),
            };
            outcomes.push(Outcome {
                was: work.note.path,
                path: work.path,
                left,
            });
        }
        Ok(outcomes)
    }

    /// The text of the agent has to be here first. Sync would bring it back over what the undo wrote.
    async fn wait_for(&self, works: &mut [Work], chosen: &[SyncPath], cx: &mut AsyncApp) {
        self.sync.update(cx, |sync, cx| sync.sync_now(cx));
        for tries in 1..=ARRIVALS {
            let mut is_complete = true;
            for work in works.iter_mut() {
                let is_waiting = matches!(work.left, None | Some(Left::Arriving));
                if !is_waiting || work.note.is_deleted || !chosen.contains(&work.note.path) {
                    continue;
                }
                let path = work.note.path.clone();
                let here = self
                    .sync
                    .read_with(cx, |sync, cx| sync.settled_content(path, cx));
                let is_here = here.await.is_some_and(|hash| Some(hash) == work.newest);
                work.left = (!is_here).then_some(Left::Arriving);
                is_complete &= is_here;
            }
            if is_complete || tries == ARRIVALS {
                return;
            }
            cx.background_executor().timer(ARRIVAL).await;
            self.read_newest(works, cx).await;
        }
    }

    /// A text from this computer may have reached the server meanwhile.
    async fn read_newest(&self, works: &mut [Work], cx: &AsyncApp) {
        let late = |work: &&mut Work| work.left == Some(Left::Arriving);
        let mut late: Vec<_> = works.iter_mut().filter(late).collect();
        let paths: Vec<_> = late.iter().map(|work| work.note.path.clone()).collect();
        let files = self.files.clone();
        let read = cx.background_spawn(async move { in_parallel(&paths, |path| files.info(path)) });
        for (work, file) in late.iter_mut().zip(read.await) {
            if let Ok(Some(file)) = file {
                work.newest = file.checksum;
            }
        }
    }

    /// Writes the last text of a deleted note where it was.
    async fn restore(&self, work: &mut Work, cx: &mut AsyncApp) {
        let (files, path) = (self.files.clone(), work.path.clone());
        let vault = self.vault(cx);
        let restored = cx.background_spawn(async move {
            let content = ServerHistory::new(files).read_latest(&path);
            let content = content.map_err(|error| match error {
                ServerError::NotFound => Left::VersionsGone,
                error => failed(&error),
            })?;
            match vault.create(&path, content) {
                Ok(_) => Ok(()),
                Err(vault::Error::AlreadyExists(_)) => Err(Left::NotRestored),
                Err(error) => Err(failed(&error)),
            }
        });
        if let Err(left) = restored.await {
            // Nothing of the note is here, so there is no text to undo either.
            work.runs = None;
            work.left = Some(left);
        }
    }

    /// A note can have the old place of another one that goes back after it, so it goes on as long
    /// as one of them moves. `moves` keeps those that stay.
    async fn move_back(
        &self,
        works: &mut [Work],
        chosen: &[SyncPath],
        moves: &mut Vec<Move>,
        cx: &mut AsyncApp,
    ) {
        let mut left: HashMap<SyncPath, Left> = HashMap::new();
        loop {
            let mut has_moved = false;
            for work in works.iter_mut() {
                let Some(back) = work.moved().filter(|back| moves.contains(back)) else {
                    continue;
                };
                if work.left.is_some() || !chosen.contains(&work.note.path) {
                    continue;
                }
                let is_free = self.open.read_with(cx, |open, _| {
                    open.vault().snapshot().entry(&back.from).is_none()
                });
                if !is_free {
                    let taken = Left::PlaceTaken {
                        is_text_undone: false,
                    };
                    left.insert(work.note.path.clone(), taken);
                    continue;
                }
                let moved =
                    link_rename::move_file(&self.open, back.to.clone(), back.from.clone(), cx);
                match moved.await {
                    Ok(_) => {
                        moves.retain(|other| *other != back);
                        left.remove(&work.note.path);
                        work.path = back.from;
                        has_moved = true;
                    }
                    Err(error) => {
                        left.insert(work.note.path.clone(), failed(&error));
                    }
                }
            }
            if !has_moved {
                break;
            }
        }
        for work in works {
            if let Some(why) = left.remove(&work.note.path) {
                work.left = Some(why);
            }
        }
    }

    /// Says whether the note has another text now.
    async fn undo_text(
        &self,
        work: &Work,
        moves: &Arc<[Move]>,
        notes: &Arc<Snapshot>,
        cx: &mut AsyncApp,
    ) -> Result<bool, Left> {
        let Some(runs) = &work.runs else {
            return Ok(false);
        };
        let runs = follow(runs, &work.path, moves, notes).ok_or(Left::VersionsGone)?;
        let place = work.note.path.clone();
        let plan = move |now: &str| {
            let has_windows_lines = now.contains("\r\n");
            let plain = text(now.as_bytes()).unwrap_or_default();
            match undo_runs(&place, plain.as_bytes(), &runs) {
                Undone::Same => Ok((Patch::default(), Done::Same)),
                Undone::Gone => Ok((Patch::default(), Done::Gone)),
                Undone::ByHand => Err(by_hand(&runs)),
                Undone::Text(text) => {
                    let text = String::from_utf8(text).map_err(|error| failed(&error))?;
                    let whole = Replacement {
                        range: 0..now.len(),
                        text: match has_windows_lines {
                            true => text.replace('\n', "\r\n"),
                            false => text,
                        },
                    };
                    Ok((Patch::new([whole]).unwrap_or_default(), Done::Changed))
                }
            }
        };
        let done =
            edit_note(&self.open, &work.path, plan, cx)
                .await
                .map_err(|error| match error {
                    EditError::Refused(left) => left,
                    error => failed(&error),
                })?;
        if done == Done::Gone {
            let trashed = self
                .open
                .update(cx, |open, cx| open.trash(work.path.clone(), cx));
            trashed.await.map_err(|error| failed(&error))?;
        }
        Ok(done != Done::Same)
    }
}
