use std::{ops::Range, path::Path, time::SystemTime};

use markdown::Frontmatter;
use notes_index::search_document;
use search::{CancelToken, Candidate, FuzzySet, Index, Query, Snapshot, Snippet, TokenKind};
use vault::{Vault, VaultPath};

use crate::{CoreError, OpenVault, open_vault::parse};

const INDEX: &str = ".pitaya/cache/search.index";
/// How many notes are read before they go into the index, so that their texts need not all fit in
/// the memory of the phone.
const BATCH: usize = 256;
/// Fewer changed notes than these are quicker read again at the next start than written each time.
const UNSAVED: usize = 64;
const MOST_PASSAGES: usize = 3;
/// How many notes with the words of a title are read for the whole title.
const MOST_MENTIONS_READ: usize = 60;

/// The words of every note. It is read on the first search.
#[derive(Default)]
pub(crate) struct SearchIndex {
    index: Option<Index>,
    unsaved: usize,
}

/// A note that a search finds.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FoundNote {
    pub path: String,
    pub title: String,
    /// Empty at the top of the vault.
    pub folder: String,
    /// How often its text has what was searched, also past the passages.
    pub matches: u32,
    pub passages: Vec<Passage>,
}

/// A part of the text of a note around what was searched, without most marks of Markdown.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Passage {
    /// Counts from zero, after the properties of the note.
    pub line: u32,
    pub parts: Vec<PassagePart>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PassagePart {
    pub text: String,
    pub is_match: bool,
}

#[uniffi::export]
impl OpenVault {
    /// The best notes for a query, which can have phrases in quotes and the filters `path:`, `file:`
    /// and `tag:`. The first search of a vault reads every note, and later ones what changed since.
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<FoundNote>, CoreError> {
        let query = Query::parse(query);
        let found = find(&self.search_snapshot(), &query, limit as usize, |_| true);
        let found = found.iter();
        Ok(found
            .filter_map(|path| found_note(&self.vault, path, &query))
            .collect())
    }

    /// The notes whose name, also with its folders, has every word of a query with the same filters.
    pub fn search_names(&self, query: &str, limit: u32) -> Result<Vec<FoundNote>, CoreError> {
        let (mut words, mut filters) = (Vec::new(), Vec::new());
        for token in Query::parse(query).tokens() {
            match token.kind {
                TokenKind::Filter(_) => filters.push(&query[token.range.clone()]),
                TokenKind::Text | TokenKind::Phrase => words.push(token.value.clone()),
            }
        }
        let index = self.search_snapshot();
        let paths = if filters.is_empty() {
            let notes = index.notes();
            notes.map(|note| note.path.to_string()).collect()
        } else {
            let filters = Query::parse(&filters.join(" "));
            find(&index, &filters, usize::MAX, |_| true)
        };
        let paths: Vec<_> = paths.iter().filter_map(|path| parse(path).ok()).collect();
        let names = paths.iter().map(|path| {
            let (name, _) = path.split_extension();
            Candidate::path(match path.parent() {
                Some(folder) => format!("{folder}/{name}"),
                None => name.to_owned(),
            })
        });
        let names: FuzzySet = names.collect();
        let found = names.search(&words.join(" "), &[], limit as usize, &CancelToken::new());
        let found = found.unwrap_or_default().into_iter();
        Ok(found.map(|found| name_of(&paths[found.index])).collect())
    }

    /// The notes with the name of the note at `path` in their text, each with the first passage.
    /// `linked` are the ones to leave out, because they link to it.
    pub fn unlinked_mentions(
        &self,
        path: &str,
        linked: Vec<String>,
        limit: u32,
    ) -> Result<Vec<FoundNote>, CoreError> {
        let path = parse(path)?;
        let name = path.split_extension().0.replace('"', " ");
        let query = Query::parse(&format!("\"{name}\""));
        let is_other = |other: &str| other != path.as_str() && linked.iter().all(|it| it != other);
        let found = find(
            &self.search_snapshot(),
            &query,
            MOST_MENTIONS_READ,
            is_other,
        );
        let mentions = found.iter().filter_map(|path| {
            let note = found_note(&self.vault, path, &query)?;
            (!note.passages.is_empty()).then_some(note)
        });
        Ok(mentions.take(limit as usize).collect())
    }
}

impl OpenVault {
    /// The index with what the files have now.
    fn search_snapshot(&self) -> Snapshot {
        self.search.lock().refresh(&self.vault)
    }
}

impl SearchIndex {
    fn refresh(&mut self, vault: &Vault) -> Snapshot {
        let file = vault.location().join(INDEX);
        let index = self.index.get_or_insert_with(|| load(&file));
        let files = vault.snapshot();
        let notes = files.entries().filter(|entry| entry.path().is_markdown());
        let notes: Vec<(&VaultPath, SystemTime)> = notes
            .filter_map(|entry| Some((entry.path(), entry.stamp()?.modified)))
            .collect();
        let on_disk = notes.iter().map(|(path, time)| (path.as_str(), *time));
        let stale = index.reconcile(on_disk);
        for batch in stale.chunks(BATCH) {
            for path in batch {
                index.remove(path);
            }
            let documents = batch.iter().filter_map(|path| {
                let note = vault.read(&VaultPath::parse(path).ok()?);
                let note = note.inspect_err(|error| log::debug!("not in the search: {error}"));
                Some(search_document(&note.ok()?))
            });
            let documents: Vec<_> = documents.collect();
            index.insert(documents);
        }
        self.unsaved += stale.len();
        let snapshot = index.snapshot();
        if self.unsaved >= UNSAVED || (self.unsaved > 0 && !file.exists()) {
            match snapshot.save(&file) {
                Ok(()) => self.unsaved = 0,
                Err(error) => log::warn!("the next start reads every note again: {error}"),
            }
        }
        snapshot
    }
}

fn load(file: &Path) -> Index {
    Index::load(file).unwrap_or_else(|error| {
        log::info!("building the search index: {error}");
        Index::new()
    })
}

fn find(
    index: &Snapshot,
    query: &Query,
    limit: usize,
    accept: impl Fn(&str) -> bool,
) -> Vec<String> {
    let found = index.search_among(query, limit, &CancelToken::new(), |note| accept(&note.path));
    let hits = found.unwrap_or_default().hits.into_iter();
    hits.map(|hit| hit.note.path.to_string()).collect()
}

/// `None` for a note that is gone since.
fn found_note(vault: &Vault, path: &str, query: &Query) -> Option<FoundNote> {
    let path = parse(path).ok()?;
    let note = vault.read(&path);
    let note = note.inspect_err(|error| log::debug!("left out of the results: {error}"));
    let text = note.ok()?.text;
    let body = Frontmatter::read(&text).map_or(0, |frontmatter| frontmatter.range().end);
    let matches = query.matches(&text[body..], MOST_PASSAGES);
    Some(FoundNote {
        matches: matches.ranges.len() as u32,
        passages: matches.snippets.iter().map(Passage::from).collect(),
        ..name_of(&path)
    })
}

fn name_of(path: &VaultPath) -> FoundNote {
    let folder = path.parent();
    FoundNote {
        path: path.as_str().to_owned(),
        title: path.split_extension().0.to_owned(),
        folder: folder.as_ref().map_or("", VaultPath::as_str).to_owned(),
        matches: 0,
        passages: Vec::new(),
    }
}

impl From<&Snippet> for Passage {
    fn from(snippet: &Snippet) -> Self {
        let mut parts = Vec::with_capacity(2 * snippet.highlights.len() + 1);
        let mut push = |range: Range<usize>, is_match| {
            if !range.is_empty() {
                let text = snippet.text[range].to_owned();
                parts.push(PassagePart { text, is_match });
            }
        };
        let mut end = 0;
        for range in &snippet.highlights {
            push(end..range.start, false);
            push(range.clone(), true);
            end = range.end;
        }
        push(end..snippet.text.len(), false);
        Self {
            line: snippet.line as u32,
            parts,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;

    use super::*;

    fn paths(found: Vec<FoundNote>) -> Vec<String> {
        found.into_iter().map(|note| note.path).collect()
    }

    #[test]
    fn finds_what_the_notes_have_now() {
        let folder = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let file = folder.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write(
            "Work/Plan.md",
            "---\ntags: [idea]\n---\n# Week\n\nÇa 🎉 **launch** day",
        );
        write("Workshop/Plan.md", "launch of the boat");
        write("Trip.md", "See the Plan, not [[Plan]]");
        let location = folder.path().to_str().unwrap();
        let vault = OpenVault::new(location).unwrap();

        let found = vault.search("path:Work/ launch", 10).unwrap();
        let part = |text: &str, is_match| PassagePart {
            text: text.into(),
            is_match,
        };
        assert_eq!(found.len(), 1);
        assert_eq!((&*found[0].path, found[0].matches), ("Work/Plan.md", 1));
        let passage = &found[0].passages[0];
        assert_eq!(passage.line, 2);
        assert_eq!(
            passage.parts[1..],
            [part("launch", true), part(" day", false)]
        );
        assert!(passage.parts[0].text.ends_with("Ça 🎉 "));

        assert_eq!(paths(vault.search_names("plan", 10).unwrap()).len(), 2);
        let named = vault.search_names("tag:idea pla", 10).unwrap();
        assert_eq!(paths(named), ["Work/Plan.md"]);
        let mentions = |linked| vault.unlinked_mentions("Work/Plan.md", linked, 10).unwrap();
        assert_eq!(paths(mentions(Vec::new())), ["Trip.md"]);
        assert_eq!(paths(mentions(vec!["Trip.md".into()])), [""; 0]);

        vault.write_text("Trip.md", "a launch", false).unwrap();
        vault.rename("Workshop/Plan.md", "Boat.md").unwrap();
        vault.delete("Work/Plan.md").unwrap();
        let mut found = paths(vault.search("launch", 10).unwrap());
        found.sort_unstable();
        assert_eq!(found, ["Boat.md", "Trip.md"]);

        drop(vault);
        write("Boat.md", "sold, and this is longer");
        let vault = OpenVault::new(location).unwrap();
        assert_eq!(paths(vault.search("launch", 10).unwrap()), ["Trip.md"]);
        assert_eq!(paths(vault.search("sold", 10).unwrap()), ["Boat.md"]);
    }
}
