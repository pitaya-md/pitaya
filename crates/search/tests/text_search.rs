use std::{sync::Arc, time::UNIX_EPOCH};

use pretty_assertions::assert_eq;
use proptest::prelude::*;
use search::{CancelToken, Document, Index, Query, TextSearch};

const NOTES: [(&str, &str); 4] = [
    (
        "Work/Plan.md",
        "# Phone\n- [ ] call **Ana** about rome\n- [x] pay the hotel\n",
    ),
    ("Work/Trip.md", "Call the hotel in Rome.\n\nThen pack."),
    ("Mine.md", "My files are in /folder/user/ on the line: here"),
    ("Empty.md", ""),
];

fn search(raw: &str) -> TextSearch {
    TextSearch::parse(raw).unwrap_or_else(|error| panic!("{raw}: {error}"))
}

fn index() -> Index {
    let mut index = Index::new();
    index.insert(NOTES.map(|(path, body)| Document {
        id: path.to_owned(),
        title: path.trim_end_matches(".md").to_owned(),
        path: path.to_owned(),
        body: body.to_owned(),
        tags: Vec::new(),
        properties: Vec::new(),
        modified: UNIX_EPOCH,
    }));
    index
}

fn body(path: &str) -> Option<Arc<str>> {
    let (_, body) = NOTES.iter().find(|(known, _)| *known == path)?;
    Some((*body).into())
}

fn found(raw: &str) -> Vec<String> {
    let found = search(raw).run(
        &index().snapshot(),
        10,
        body,
        &CancelToken::new(),
        |left, right| left.path.cmp(&right.path),
    );
    let found = found.expect("nothing cancels the search").hits;
    found.iter().map(|hit| hit.note.path.to_string()).collect()
}

/// The parts of the text that are marked, with the first line that shows.
fn marked(raw: &str, text: &str) -> (Vec<String>, Option<String>) {
    let matches = search(raw).matches(text, 0, 3);
    let marked = matches.ranges.iter();
    (
        marked.map(|range| text[range.clone()].to_owned()).collect(),
        matches.snippets.into_iter().next().map(|first| first.text),
    )
}

#[test]
fn operators_narrow_what_the_words_find() {
    for (raw, expected) in [
        ("hotel rome", &["Work/Plan.md", "Work/Trip.md"][..]),
        ("line:(hotel rome)", &["Work/Trip.md"]),
        ("rome task:call", &["Work/Plan.md"]),
        ("task:\"\"", &["Work/Plan.md"]),
        ("match-case:Call", &["Work/Trip.md"]),
        ("/h[ao]te./ path:work", &["Work/Plan.md", "Work/Trip.md"]),
        ("line:hotel line:rome", &["Work/Plan.md", "Work/Trip.md"]),
        ("task:hotel line:pack", &[]),
        ("/folder/user/", &["Mine.md"]),
        ("line: here", &["Mine.md"]),
    ] {
        assert_eq!(found(raw), expected, "{raw}");
    }
}

#[test]
fn shows_the_places_that_the_operators_ask_for() {
    let (_, plan) = NOTES[0];
    let shown = |raw: &str| marked(raw, plan);
    assert_eq!(shown("task:call").0, ["call"]);
    assert_eq!(shown("task:(ana rome -hotel)").0, ["Ana", "rome"]);
    assert_eq!(shown("/^- \\[x\\]/").0, ["pay the hotel"]);
    assert_eq!(shown("task-done:\"\"").0, ["pay the hotel"]);
    assert_eq!(shown("hotel /r.me/").0, ["rome", "hotel"]);
    let long = format!("a {}", "word ".repeat(500));
    let (marks, snippet) = marked("/a .*/", &long);
    assert_eq!(marks.len(), 1);
    assert!(snippet.is_some_and(|text| text.chars().count() < 250));
}

#[test]
fn says_what_it_cannot_ask() {
    for (raw, message) in [
        (
            "hotel match-case:[status:Draft]",
            "“[property]” does not work in this search",
        ),
        ("/ca[l/", "“/ca[l/” does not work: unclosed character class"),
    ] {
        let error = TextSearch::parse(raw).expect_err(raw);
        assert_eq!(error.to_string(), message);
    }
}

proptest! {
    /// Nobody who does not use the operators may find something else because of them.
    #[test]
    fn a_search_without_operators_is_the_query(
        raw in r#"([-()\[\]:" ]|OR|tag:|path:"?|file:|line: |/home/|/|é|hotel|call ){0,20}"#,
    ) {
        // Only an operator can be wrong.
        let Ok(search) = TextSearch::parse(&raw) else {
            return Err(TestCaseError::reject("has an operator"));
        };
        let query = Query::parse(&raw);
        let filters = query.tokens().iter().filter(|token| {
            matches!(token.kind, search::TokenKind::Filter(_))
        });
        let has_operator = !filters.map(|token| &token.range).eq(search.chips());
        prop_assume!(!has_operator);
        prop_assert_eq!(search.is_empty(), query.is_empty());
        let (index, cancel) = (index().snapshot(), CancelToken::new());
        let expected = index.search(&query, 10, &cancel);
        let found = search.run(&index, 10, body, &cancel, |_, _| std::cmp::Ordering::Equal);
        prop_assert_eq!(found, expected);
        for (_, body) in NOTES {
            prop_assert_eq!(search.matches(body, 0, 3), query.matches(body, 3));
        }
    }

    #[test]
    fn reads_any_text(raw in r#"([-()\[\]:"\\/ ]|OR|tag:|path:"|line:|task:|match-case:|é|a){0,40}"#) {
        if let Ok(search) = TextSearch::parse(&raw) {
            for chip in search.chips() {
                prop_assert!(raw.get(chip.clone()).is_some());
            }
            search.matches("- [ ] é a\n\n# a\n**a** é", 0, 3);
        }
    }
}
