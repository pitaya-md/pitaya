//! The behaviour that `packages/search` guarantees, asked of the Rust crate.

use std::time::UNIX_EPOCH;

use pretty_assertions::assert_eq;
use search::{CancelToken, Document, Index, Query, SearchResults};

fn note(path: &str, title: &str, body: &str) -> Document {
    Document {
        id: path.to_owned(),
        title: title.to_owned(),
        path: path.to_owned(),
        body: body.to_owned(),
        tags: Vec::new(),
        properties: Vec::new(),
        modified: UNIX_EPOCH,
    }
}

fn search(index: &Index, raw: &str, limit: usize) -> SearchResults {
    let query = Query::parse(raw);
    let snapshot = index.snapshot();
    snapshot
        .search(&query, limit, &CancelToken::new())
        .expect("nothing cancels the search")
}

fn ids(index: &Index, raw: &str) -> Vec<String> {
    let mut ids: Vec<String> = search(index, raw, 100)
        .hits
        .iter()
        .map(|hit| hit.note.id.to_string())
        .collect();
    ids.sort();
    ids
}

#[test]
fn searches_the_new_text_after_a_note_is_replaced_or_removed() {
    let mut index = Index::new();
    index.insert([
        note("folder/a.md", "a", "alpha"),
        note("b.md", "b", "alpha"),
    ]);
    index.insert([note("b.md", "b", "beta")]);
    assert_eq!(ids(&index, "alpha"), ["folder/a.md"]);
    assert_eq!(index.remove_folder("folder"), 1);
    assert_eq!(ids(&index, "alpha"), [""; 0]);
    assert_eq!(ids(&index, "beta"), ["b.md"]);
}

#[test]
fn filters_combine_with_text() {
    let mut index = Index::new();
    let mut plan = note("Work/Pitaya/plan.md", "Plan", "release dates");
    plan.tags = vec!["Project/App".to_owned()];
    let mut log = note("Work/log.md", "Log", "release notes");
    log.tags = vec!["daily".to_owned()];
    index.insert([plan, log, note("home.md", "Home", "release party")]);

    assert_eq!(
        ids(&index, "release"),
        ["Work/Pitaya/plan.md", "Work/log.md", "home.md"]
    );
    assert_eq!(
        ids(&index, "release path:work"),
        ["Work/Pitaya/plan.md", "Work/log.md"]
    );
    assert_eq!(ids(&index, "release tag:project"), ["Work/Pitaya/plan.md"]);
    assert_eq!(ids(&index, "TAG:#daily"), ["Work/log.md"]);
    assert_eq!(
        ids(&index, "tag:daily tag:project"),
        ["Work/Pitaya/plan.md", "Work/log.md"]
    );
    assert_eq!(ids(&index, "file:home path:work"), [""; 0]);
}
