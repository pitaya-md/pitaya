//! Reading: small passages within a budget, the briefing, similar memories and upkeep.

mod answer;
mod library;
mod outline;
mod passage;
mod rank;
mod request;
mod sentence;
mod similar;
mod tokens;
mod upkeep;
mod words;

use language::tr;
use std::{cmp::Reverse, collections::BTreeSet, sync::Arc};

use jiff::Timestamp;
use search::{CancelToken, Hit, Snapshot};
use vault::{Vault, VaultPath};

use crate::{Access, Kind, MemoryNote, Status, link::names};

pub use answer::Answer;
pub use passage::{Origin, Passage};
pub use request::{Budget, Request, Statuses};
pub use similar::{Draft, Similar, Sureness};
pub use tokens::estimate_tokens;
pub use upkeep::{Duplicate, StillLinked, Upkeep};

use library::{CatalogEntry, Library, body_start};
use outline::LONG_SECTION;
use passage::Source;
use rank::Weights;
use similar::Statement;
use words::terms;

/// Notes read for one recall. The index has ranked them, so the best passages are in the first.
const NOTES_READ: usize = 40;
/// A note or passage that answers much less of the query than the best one is not a match.
const NOTE_FLOOR: f32 = 0.45;
const PASSAGE_FLOOR: f32 = 0.5;
/// How much the place of the note in the index counts beside the passage itself.
const NOTE_SHARE: f32 = 0.2;
/// Of two passages that answer as much, the shorter one is better.
const LENGTH_COST: f32 = 0.5;
/// A memory was written to be recalled, so it comes before a note that answers as much.
const MEMORY_LEAD: f32 = 1.3;
/// What the first line and the source of one passage take at most, for notes with short names.
const FRAME: usize = 100;
/// The briefing shows the start of many memories instead of all of a few.
const BRIEFING_PASSAGE: usize = 120;
const MAX_SIMILAR: usize = 5;
const SIMILAR_READ: usize = 20;
/// A briefing within any sensible budget is full long before.
const BRIEFING_READ: usize = 100;

#[derive(Debug, thiserror::Error)]
pub enum RecallError {
    /// Says the same for a note that does not exist, so that an agent cannot probe the vault.
    #[error("{}", tr!("{note} is not a note that agents may read", note = .0))]
    NotReadable(VaultPath),
    #[error("{}", tr!("{path} has no heading {heading:?}"))]
    NoHeading { path: VaultPath, heading: String },
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Index(#[from] search::SaveError),
}

/// Reads the memories and notes of one vault. Every call takes the access of the moment, first
/// brings the index in line with the vault, and blocks, so call it from a background thread.
pub struct Recall {
    vault: Vault,
    library: Option<Library>,
}

impl Recall {
    /// Touches nothing. The index is read, or built in `.pitaya/cache/memory`, on the first call
    /// that has an `Access`.
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            library: None,
        }
    }

    /// Brings the index in line with the vault. The other calls do this themselves; call it to pay
    /// for the first build at a moment of your choice. Fails when the index cannot be stored,
    /// which only makes the next start slower.
    pub fn refresh(&mut self, access: &Access) -> Result<(), RecallError> {
        let library = self
            .library
            .get_or_insert_with(|| Library::load(&self.vault, access));
        Ok(library.refresh(&self.vault, access)?)
    }

    fn library(&mut self, access: &Access) -> &Library {
        let library = self
            .library
            .get_or_insert_with(|| Library::load(&self.vault, access));
        if let Err(error) = library.refresh(&self.vault, access) {
            log::warn!("{error}");
        }
        library
    }

    /// The best passages for a query, best first. Without a query, the start of the newest
    /// memories.
    pub fn recall(&mut self, access: &Access, request: &Request) -> Result<Answer, RecallError> {
        if request.query.trim().is_empty() {
            return self.newest(access, request, |_| 0);
        }
        let library = self.library(access);
        let memories = library.memories.snapshot();
        let notes = library.notes.snapshot();
        let weights = Weights::new(terms(&request.query), &[&memories, &notes]);
        let takes_notes = request.kinds.is_empty() && request.statuses != Statuses::Superseded;
        let mut hits = rank(&memories, &weights, |note| {
            library
                .memory(&note.path)
                .is_some_and(|memory| request.accepts(memory))
        });
        if takes_notes {
            hits.extend(rank(&notes, &weights, |_| true));
        }
        hits.sort_by(|left, right| right.score.total_cmp(&left.score));
        let best = hits.first().map_or(0.0, |hit| hit.score);
        hits.retain(|hit| hit.score >= NOTE_FLOOR * best);
        let mut matched: BTreeSet<_> = hits.iter().map(|hit| hit.note.path.to_string()).collect();

        let limit = passage_limit(request.budget);
        let mut failures = Failures::default();
        let mut passages: Vec<(f32, Reverse<bool>, Passage)> = Vec::new();
        for hit in hits.iter().take(NOTES_READ) {
            let Some(source) = failures.pass_over(self.open_hit(access, hit)) else {
                continue;
            };
            let is_wanted = match source.memory() {
                Some(memory) => request.accepts(memory),
                None => takes_notes && !access.can_write(&source.note.path),
            };
            if !is_wanted {
                continue;
            }
            let is_reviewed = source.memory().is_some_and(|memory| memory.is_reviewed);
            for piece in source.outline().pieces(limit) {
                let passage = source.passage(piece);
                if let Some(score) = score(&passage, &weights, hit.score) {
                    passages.push((score, Reverse(is_reviewed), passage));
                }
            }
        }
        passages.sort_by(|left, right| right.0.total_cmp(&left.0).then(left.1.cmp(&right.1)));
        let best = passages.first().map_or(0.0, |(score, ..)| *score);
        passages.retain(|(score, ..)| *score >= PASSAGE_FLOOR * best);
        let passages = passages.into_iter().map(|(_, _, passage)| passage);
        let start_of = |path: &VaultPath| {
            let source = failures.pass_over(self.open(access, path))?;
            let is_wanted = source
                .memory()
                .is_some_and(|memory| request.accepts(memory));
            let first = source.outline().pieces(limit).into_iter().next()?;
            is_wanted.then(|| source.passage(first))
        };
        let passages = with_disputed(passages.collect(), start_of);
        matched.extend(passages.iter().map(|passage| passage.path.to_string()));
        let answer = Answer::within(request.budget, limit, passages, matched.len());
        failures.unless_answered(answer)
    }

    /// What a session should know before it starts: preferences and active decisions, then the
    /// other memories, newest first, of the project and of no project.
    pub fn briefing(
        &mut self,
        access: &Access,
        project: Option<&str>,
        budget: Budget,
    ) -> Result<Answer, RecallError> {
        let request = Request {
            project: project.map(str::to_owned),
            ..Request::new("", budget)
        };
        self.newest(access, &request, |memory| match memory.kind {
            Kind::Preference => 0,
            Kind::Decision => 1,
            Kind::Fact | Kind::Procedure => 2,
        })
    }

    fn newest(
        &mut self,
        access: &Access,
        request: &Request,
        group: impl Fn(&MemoryNote) -> u8,
    ) -> Result<Answer, RecallError> {
        let library = self.library(access);
        let mut memories: Vec<(&VaultPath, &CatalogEntry, &Arc<MemoryNote>)> = library
            .all_memories()
            .filter(|(_, _, memory)| request.accepts(memory))
            .collect();
        memories.sort_by_cached_key(|(path, entry, memory)| {
            (group(memory), Reverse(entry.time()), (*path).clone())
        });
        let matched = memories.len();
        let paths = memories.iter().take(BRIEFING_READ);
        let paths = library.beside_doubts(paths.map(|(path, ..)| (*path).clone()));
        let limit = passage_limit(request.budget).min(BRIEFING_PASSAGE);
        let mut failures = Failures::default();
        let starts = paths.iter().filter_map(|path| {
            let source = failures.pass_over(self.open(access, path))?;
            let is_wanted = source
                .memory()
                .is_some_and(|memory| request.accepts(memory));
            let first = source.outline().pieces(limit).into_iter().next()?;
            is_wanted.then(|| source.passage(first))
        });
        let answer = Answer::within(request.budget, limit, starts, matched);
        failures.unless_answered(answer)
    }

    /// A whole section with the sections below it, whatever its size. `heading` is a heading or the
    /// end of a trail, such as `Storage` or `Design > Storage`. Without one, the text before the
    /// first heading, or the whole note when it starts with a heading. Headings that repeat give
    /// one passage each.
    pub fn read_section(
        &mut self,
        access: &Access,
        path: &VaultPath,
        heading: Option<&str>,
    ) -> Result<Answer, RecallError> {
        let source = self
            .open(access, path)?
            .ok_or_else(|| RecallError::NotReadable(path.clone()))?;
        let outline = source.outline();
        let pieces = match heading {
            Some(heading) => outline.sections(heading),
            None => outline.opening().into_iter().collect(),
        };
        if let (Some(heading), true) = (heading, pieces.is_empty()) {
            return Err(RecallError::NoHeading {
                path: path.clone(),
                heading: heading.to_owned(),
            });
        }
        let passages = pieces.into_iter().map(|piece| source.passage(piece));
        Ok(Answer::of(passages.collect()))
    }

    /// The active memories that may already say what the draft says, most alike first. Only
    /// memories of the same project, or where one of the two has no project.
    pub fn similar(
        &mut self,
        access: &Access,
        draft: &Draft<'_>,
    ) -> Result<Vec<Similar>, RecallError> {
        let library = self.library(access);
        let memories = library.memories.snapshot();
        let statement = Statement::new(draft.title, draft.text);
        let is_comparable = |memory: &MemoryNote| {
            let projects = draft.project.zip(memory.project.as_deref());
            memory.status == Status::Active && projects.is_none_or(|(left, right)| left == right)
        };
        let weights = Weights::new(statement.words().cloned(), &[&memories]);
        let mut hits = rank(&memories, &weights, |note| {
            library
                .memory(&note.path)
                .is_some_and(|memory| is_comparable(memory))
        });
        hits.truncate(SIMILAR_READ);
        let mut similar = Vec::new();
        for hit in hits {
            let Some(source) = self.open_hit(access, &hit)? else {
                continue;
            };
            let Some(memory) = source.memory().filter(|memory| is_comparable(memory)) else {
                continue;
            };
            let other = statement_of(&source.note.text, memory);
            let weights = Weights::new(
                statement.words().chain(other.words()).cloned(),
                &[&memories],
            );
            let first = source.outline().pieces(BRIEFING_PASSAGE).into_iter().next();
            if let (Some((sureness, likeness)), Some(first)) =
                (statement.compare(&other, |word| weights.of(word)), first)
            {
                let mut passage = source.passage(first);
                passage.cut(BRIEFING_PASSAGE);
                similar.push(Similar {
                    memory: Arc::clone(memory),
                    passage,
                    sureness,
                    likeness,
                });
            }
        }
        similar.sort_by(|left, right| {
            (right.sureness.cmp(&left.sureness)).then(right.likeness.total_cmp(&left.likeness))
        });
        similar.truncate(MAX_SIMILAR);
        Ok(similar)
    }

    /// Lists for a person who tidies up. `old` holds what nobody changed since `untouched_since`.
    /// Reads every memory, so it takes longer than the other calls.
    pub fn upkeep(
        &mut self,
        access: &Access,
        untouched_since: Timestamp,
    ) -> Result<Upkeep, RecallError> {
        let library = self.library(access);
        let memories = library.memories.snapshot();
        let notes = library.notes.snapshot();
        let mut upkeep = Upkeep::default();

        let replacements: Vec<(&str, &VaultPath)> = library
            .all_memories()
            .flat_map(|(path, _, memory)| memory.supersedes.iter().map(move |link| (&**link, path)))
            .collect();
        let mut active: Vec<(VaultPath, Timestamp)> = Vec::new();
        for (path, entry, memory) in library.all_memories() {
            if memory.status == Status::Active {
                active.push((path.clone(), entry.time()));
                if entry.changed() < untouched_since {
                    upkeep.old.push((path.clone(), Arc::clone(memory)));
                }
                continue;
            }
            let name = Weights::new(terms(path.split_extension().0), &[&memories]);
            let replaced_by: BTreeSet<&VaultPath> = replacements
                .iter()
                .filter(|(link, _)| names(link, path))
                .map(|(_, other)| *other)
                .collect();
            let links_here = |note: &search::Note| {
                note.tags().any(|link| names(link, path)) && *note.path != *path.as_str()
            };
            let linked_from: Vec<VaultPath> = [&memories, &notes]
                .into_iter()
                .flat_map(|index| rank(index, &name, links_here))
                .filter_map(|hit| VaultPath::parse(&hit.note.path).ok())
                .filter(|other| !replaced_by.contains(other))
                .collect();
            if !linked_from.is_empty() {
                upkeep.still_linked.push(StillLinked {
                    path: path.clone(),
                    linked_from,
                });
            }
        }
        upkeep
            .old
            .sort_by_cached_key(|(path, _)| library.catalog.get(path).map(CatalogEntry::changed));
        active.sort_by(|left, right| (left.1, &left.0).cmp(&(right.1, &right.0)));
        upkeep.duplicates = self.duplicates(access, &active)?;
        Ok(upkeep)
    }

    /// `active` is in the order in which the memories were made.
    fn duplicates(
        &self,
        access: &Access,
        active: &[(VaultPath, Timestamp)],
    ) -> Result<Vec<Duplicate>, RecallError> {
        let mut projects = Vec::new();
        let mut paths = Vec::new();
        let mut statements = Vec::new();
        for (path, _) in active {
            if let Some(source) = self.open(access, path)?
                && let Some(memory) = source.memory()
            {
                statements.push(statement_of(&source.note.text, memory));
                projects.push(memory.project.clone());
                paths.push(path);
            }
        }
        let pairs = similar::duplicates(&statements).into_iter();
        Ok(pairs
            .filter(|(older, newer, ..)| projects[*older] == projects[*newer])
            .map(|(older, newer, sureness, likeness)| Duplicate {
                older: paths[older].clone(),
                newer: paths[newer].clone(),
                sureness,
                likeness,
            })
            .collect())
    }

    /// Deletes the index from the disk and forgets it, for when the feature is turned off.
    pub fn delete_index(&mut self) -> Result<(), RecallError> {
        self.library = None;
        Library::delete(&self.vault).map_err(|error| RecallError::Index(error.into()))
    }

    /// The only way to the text of a note. Nothing for a note that the agent may not read, that is
    /// gone or that holds no text.
    fn open(&self, access: &Access, path: &VaultPath) -> Result<Option<Source>, RecallError> {
        if !access.can_read(path) || !path.is_markdown() {
            return Ok(None);
        }
        let note = match self.vault.read(path) {
            Ok(note) if access.can_read(&note.path) => note,
            Ok(_)
            | Err(
                vault::Error::NotFound(_)
                | vault::Error::IsFolder(_)
                | vault::Error::NotUtf8(_)
                | vault::Error::Symlink(_),
            ) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let memory = access
            .can_write(&note.path)
            .then(|| MemoryNote::read(&note.text).ok())
            .flatten();
        let origin = memory.map_or(Origin::Note, |memory| Origin::Memory(Arc::new(memory)));
        let library = self.library.as_ref();
        let disagrees_with = library.and_then(|library| library.disputed.get(path));
        let disagrees_with = disagrees_with.cloned().unwrap_or_default();
        Ok(Source::new(note, origin, disagrees_with))
    }

    fn open_hit(&self, access: &Access, hit: &Hit) -> Result<Option<Source>, RecallError> {
        match VaultPath::parse(&hit.note.path) {
            Ok(path) => self.open(access, &path),
            Err(_) => Ok(None),
        }
    }
}

/// One note that cannot be read must not keep the others from an agent. When there are no others,
/// the agent must not take the failure for an empty vault.
#[derive(Default)]
struct Failures(Option<RecallError>);

impl Failures {
    fn pass_over(&mut self, opened: Result<Option<Source>, RecallError>) -> Option<Source> {
        opened.unwrap_or_else(|error| {
            log::warn!("recall leaves out a note: {error}");
            self.0.get_or_insert(error);
            None
        })
    }

    fn unless_answered(self, answer: Answer) -> Result<Answer, RecallError> {
        match self.0 {
            Some(error) if answer.passages.is_empty() => Err(error),
            _ => Ok(answer),
        }
    }
}

/// How well a passage answers the query, or nothing when it has none of its words.
fn score(passage: &Passage, weights: &Weights, note_score: f32) -> Option<f32> {
    let name = passage.path.split_extension().0;
    let headings = format!("{name}\n{}", passage.trail.join("\n"));
    let answered = weights.answered_by(&headings, &passage.text);
    let length = passage.tokens as f32 / LONG_SECTION as f32;
    let lead = match passage.origin {
        Origin::Memory(_) => MEMORY_LEAD,
        Origin::Note => 1.0,
    };
    (answered > 0.0)
        .then(|| lead * (answered + NOTE_SHARE * note_score) / (1.0 + LENGTH_COST * length))
}

/// Every note that has some of the words, best first. The scores say how much of the words a note
/// answers, from 0 to 1, so they hold across indexes.
fn rank(index: &Snapshot, words: &Weights, accept: impl Fn(&search::Note) -> bool) -> Vec<Hit> {
    let never = CancelToken::new();
    let mut hits = index
        .search_among(&words.query(), usize::MAX, &never, accept)
        .unwrap_or_default()
        .hits;
    for hit in &mut hits {
        hit.score /= words.total();
    }
    hits
}

/// Puts the best passage of each memory that disagrees with one right after it, so that an agent does
/// not get one side alone. `start_of` is for those that did not answer the query themselves.
fn with_disputed(
    passages: Vec<Passage>,
    mut start_of: impl FnMut(&VaultPath) -> Option<Passage>,
) -> Vec<Passage> {
    let mut told: BTreeSet<VaultPath> = BTreeSet::new();
    let mut together: Vec<Passage> = Vec::with_capacity(passages.len());
    for passage in &passages {
        if together.contains(passage) {
            continue;
        }
        told.insert(passage.path.clone());
        together.push(passage.clone());
        for other in &passage.disagrees_with {
            if told.insert(other.clone()) {
                let found = passages.iter().find(|passage| passage.path == *other);
                together.extend(found.cloned().or_else(|| start_of(other)));
            }
        }
    }
    together
}

fn passage_limit(budget: Budget) -> usize {
    budget.tokens() - FRAME
}

fn statement_of(text: &str, memory: &MemoryNote) -> Statement {
    let title = memory.title.as_deref().unwrap_or_default();
    Statement::new(title, &text[body_start(text)..])
}
