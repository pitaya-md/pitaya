use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, UNIX_EPOCH},
};

use pretty_assertions::assert_eq;
use proptest::prelude::*;
use search::{
    CancelToken, Candidate, Document, FuzzySet, Index, LoadError, Query, SearchResults, Snapshot,
};

fn note(id: &str, body: &str) -> Document {
    Document {
        id: id.to_owned(),
        title: id.to_owned(),
        path: format!("{id}.md"),
        body: body.to_owned(),
        tags: Vec::new(),
        properties: Vec::new(),
        modified: UNIX_EPOCH,
    }
}

fn index_of(notes: impl IntoIterator<Item = Document>) -> Index {
    let mut index = Index::new();
    index.insert(notes);
    index
}

fn search(snapshot: &Snapshot, raw: &str) -> SearchResults {
    let query = Query::parse(raw);
    snapshot
        .search(&query, 1_000, &CancelToken::new())
        .expect("nothing cancels the search")
}

fn ids(index: &Index, raw: &str) -> Vec<String> {
    let results = search(&index.snapshot(), raw);
    let ids = results.hits.iter().map(|hit| hit.note.id.to_string());
    ids.collect()
}

fn fuzzy(names: &[&str], query: &str, recent: &[usize]) -> Vec<String> {
    let set: FuzzySet = names.iter().map(|name| Candidate::path(*name)).collect();
    let found = set
        .search(query, recent, 100, &CancelToken::new())
        .expect("nothing cancels the search");
    let texts = found.iter().map(|found| names[found.index].to_owned());
    texts.collect()
}

#[test]
fn folds_diacritics_in_both_directions() {
    let index = index_of([note("a", "Ação imediata"), note("b", "acao")]);
    for raw in ["acao", "AÇÃO", "ac\u{327}a\u{303}o"] {
        assert_eq!(ids(&index, raw).len(), 2, "{raw}");
    }
    assert_eq!(fuzzy(&["Plano de Ação"], "acao", &[]), ["Plano de Ação"]);
    assert_eq!(fuzzy(&["acao"], "ação", &[]), ["acao"]);
}

#[test]
fn the_typed_word_outranks_prefixes_and_typos() {
    let mut notes: Vec<Document> = (0..20).map(|n| note(&format!("f{n}"), "filler")).collect();
    notes.extend([
        note("typo", "planer here"),
        note("prefix", "planners here"),
        note("exact", "planner here"),
    ]);
    assert_eq!(
        ids(&index_of(notes), "planner"),
        ["exact", "prefix", "typo"]
    );
}

#[test]
fn tolerates_one_or_two_typos_by_length() {
    let index = index_of([
        note("a", "meeting"),
        note("b", "architecture"),
        note("c", "cat"),
    ]);
    assert_eq!(ids(&index, "meetnig"), ["a"]);
    assert_eq!(ids(&index, "arhcitectrue"), ["b"]);
    assert_eq!(ids(&index, "cut"), [""; 0]);
}

#[test]
fn finds_text_in_scripts_without_spaces() {
    let index = index_of([note("a", "東京都の会議"), note("b", "京都")]);
    assert_eq!(ids(&index, "東京"), ["a"]);
}

#[test]
fn a_search_among_some_notes_neither_shows_nor_counts_the_others() {
    let index = index_of(["a", "b", "c", "d"].map(|id| note(id, "same words")));
    let accept = |note: &search::Note| &*note.id != "a" && &*note.id != "b";
    let query = Query::parse("words");
    let results = index
        .snapshot()
        .search_among(&query, 1, &CancelToken::new(), accept)
        .expect("nothing cancels the search");
    assert_eq!((&*results.hits[0].note.id, results.total), ("c", 2));
}

#[test]
fn a_sorted_search_takes_its_first_notes_from_all_that_match() {
    let index = index_of(["a", "b", "c", "d"].map(|id| note(id, "same words")));
    let last_first = |left: &search::Note, right: &search::Note| right.id.cmp(&left.id);
    let query = Query::parse("words");
    let results = index
        .snapshot()
        .search_sorted(&query, 2, &CancelToken::new(), last_first)
        .expect("nothing cancels the search");
    let found: Vec<_> = results.hits.iter().map(|hit| &*hit.note.id).collect();
    assert_eq!((found, results.total), (vec!["d", "c"], 4));
}

#[test]
fn reconcile_reports_new_and_modified_notes_and_drops_missing_ones() {
    let mut index = index_of([note("a", "alpha"), note("b", "alpha"), note("c", "alpha")]);
    let later = UNIX_EPOCH + Duration::from_micros(1);
    let stale = index.reconcile([("a", UNIX_EPOCH), ("b", later), ("d", UNIX_EPOCH)]);
    assert_eq!(stale, ["b", "d"]);
    assert_eq!(ids(&index, "alpha"), ["a", "b"]);
}

#[test]
fn a_saved_index_comes_back_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("cache/search-index");
    let mut index = index_of((0..40).map(|n| note(&format!("n{n}"), "alpha ação beta")));
    index.remove("n7");
    index.snapshot().save(&path).unwrap();
    let loaded = Index::load(&path).unwrap();
    for raw in ["alpha", "acao", "\"acao beta\"", "n1", "path:x"] {
        assert_eq!(
            search(&loaded.snapshot(), raw),
            search(&index.snapshot(), raw)
        );
    }
}

#[test]
fn a_purged_index_stores_nothing_of_removed_notes() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("index");
    let mut index = index_of(["a", "b", "c", "d"].map(|id| note(id, &format!("common only{id}"))));
    index.remove("b");
    index.purge();
    index.snapshot().save(&path).expect("the index is written");
    let bytes = std::fs::read(&path).expect("the index is there");
    let stored = String::from_utf8_lossy(&bytes).into_owned();
    assert!(stored.contains("onlya") && !stored.contains("onlyb"));
    assert_eq!(ids(&index, "common"), ["a", "c", "d"]);
    assert_eq!(ids(&index, "\"onlyc\""), ["c"]);
}

#[test]
fn an_unusable_file_is_reported_by_cause() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("search-index");
    assert!(matches!(Index::load(&path), Err(LoadError::Io(_))));
    index_of([note("a", "alpha")])
        .snapshot()
        .save(&path)
        .unwrap();
    let saved = std::fs::read(&path).unwrap();

    let mut other_version = saved.clone();
    other_version[8] ^= 0xff;
    std::fs::write(&path, other_version).unwrap();
    assert!(matches!(Index::load(&path), Err(LoadError::Version { .. })));

    for length in 0..saved.len() {
        std::fs::write(&path, &saved[..length]).unwrap();
        assert!(
            matches!(Index::load(&path), Err(LoadError::Corrupt)),
            "{length}"
        );
    }
    for position in (0..saved.len()).filter(|position| !(8..12).contains(position)) {
        let mut damaged = saved.clone();
        damaged[position] ^= 0x10;
        std::fs::write(&path, damaged).unwrap();
        assert!(
            matches!(Index::load(&path), Err(LoadError::Corrupt)),
            "{position}"
        );
    }
}

#[derive(Clone, Debug)]
enum Step {
    Insert(Vec<(u8, String)>),
    Remove(u8),
    RemoveFolder(u8),
    Reload,
}

fn step() -> impl Strategy<Value = Step> {
    let word = prop::sample::select(vec![
        "alpha",
        "alphabet",
        "alpine",
        "beta",
        "betas",
        "ação",
        "gamma",
        "東京",
        "c++",
        "[[gamma]]",
        "**beta**",
        "x-y",
        "\n",
    ]);
    let body = prop::collection::vec(word, 0..12).prop_map(|words| words.join(" "));
    prop_oneof![
        6 => prop::collection::vec((0u8..24, body), 1..6).prop_map(Step::Insert),
        2 => (0u8..24).prop_map(Step::Remove),
        1 => (0u8..3).prop_map(Step::RemoveFolder),
        1 => Just(Step::Reload),
    ]
}

fn numbered(number: u8, body: &str) -> Document {
    let mut document = note(&format!("n{number}"), body);
    document.path = format!("f{}/n{number}.md", number % 3);
    document.title = body.split(' ').next().unwrap_or_default().to_owned();
    document.tags = vec![format!("t{}", number % 4)];
    document.modified += Duration::from_secs(u64::from(number % 5));
    document
}

const QUERIES: [&str; 13] = [
    "alpha",
    "a",
    "alpah",
    "alpha beta",
    "\"alpha beta\"",
    "\"beta al",
    "acao gamma",
    "x-y",
    "東京",
    "tag:t1",
    "path:f2 beta",
    "\"gamma\" alpha",
    "file:alp",
];

/// For these, a note is a result exactly when its title or body has something to highlight.
const SINGLE_CLAUSE: [&str; 7] = [
    "alpha",
    "a",
    "alpah",
    "\"alpha beta\"",
    "\"beta al",
    "x-y",
    "東京",
];

proptest! {
    #[test]
    fn incremental_updates_equal_a_fresh_index(steps in prop::collection::vec(step(), 1..40)) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index");
        let mut index = Index::new();
        let mut expected = BTreeMap::new();
        for step in steps {
            match step {
                Step::Insert(notes) => {
                    index.insert(notes.iter().map(|(number, body)| numbered(*number, body)));
                    expected.extend(notes);
                }
                Step::Remove(number) => {
                    let removed = expected.remove(&number).is_some();
                    prop_assert_eq!(index.remove(&format!("n{number}")), removed);
                }
                Step::RemoveFolder(folder) => {
                    let before = expected.len();
                    expected.retain(|number, _| number % 3 != folder);
                    let removed = index.remove_folder(&format!("f{folder}"));
                    prop_assert_eq!(removed, before - expected.len());
                }
                Step::Reload => {
                    index.snapshot().save(&path).unwrap();
                    index = Index::load(&path).unwrap();
                }
            }
        }
        let fresh = index_of(expected.iter().map(|(number, body)| numbered(*number, body)));
        prop_assert_eq!(index.len(), expected.len());
        for raw in QUERIES {
            let found = search(&index.snapshot(), raw);
            prop_assert_eq!(&found, &search(&fresh.snapshot(), raw), "{}", raw);
            if SINGLE_CLAUSE.contains(&raw) {
                let query = Query::parse(raw);
                let shows = |number: &u8, body: &str| {
                    let title = numbered(*number, body).title;
                    let in_title = !query.highlights(&title).is_empty();
                    in_title || !query.matches(body, 0).ranges.is_empty()
                };
                let shown = expected.iter().filter(|(number, body)| shows(number, body));
                let shown: BTreeSet<String> = shown.map(|(n, _)| format!("n{n}")).collect();
                let hits = found.hits.iter().map(|hit| hit.note.id.to_string());
                prop_assert_eq!(hits.collect::<BTreeSet<_>>(), shown, "{}", raw);
            }
        }
    }

    #[test]
    fn hostile_input_never_panics(raw in any::<String>(), body in any::<String>()) {
        let index = index_of([note(&raw, &body), note("b", &raw)]);
        let query = Query::parse(&raw);
        for token in query.tokens() {
            prop_assert!(raw.get(token.range.clone()).is_some());
            search::remove_token(&raw, token);
        }
        search(&index.snapshot(), &raw);
        check_matches(&query, &body);
        let set: FuzzySet = [&raw, &body].into_iter().map(|text| Candidate::path(text.as_str())).collect();
        for found in set.search(&raw, &[], 10, &CancelToken::new()).unwrap() {
            for range in found.ranges {
                prop_assert!([&raw, &body][found.index].get(range).is_some());
            }
        }
    }
}

fn check_matches(query: &Query, body: &str) {
    let matches = query.matches(body, 3);
    for range in &matches.ranges {
        assert!(body.get(range.clone()).is_some_and(|text| !text.is_empty()));
    }
    for snippet in &matches.snippets {
        for range in &snippet.highlights {
            assert!(snippet.text.get(range.clone()).is_some());
        }
    }
}
