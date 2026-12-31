use pretty_assertions::assert_eq;
use serde::Deserialize;

use super::fixture;
use crate::{ContentHash, SyncPreferences, SyncRules};

#[derive(Deserialize)]
struct Rules {
    paths: Vec<String>,
    preferences: Vec<Preferences>,
    patterns: Vec<Pattern>,
    hashes: Vec<Hash>,
}

#[derive(Deserialize)]
struct Preferences {
    preferences: SyncPreferences,
    normalized: SyncPreferences,
    ignored: Vec<String>,
    skipped: Vec<String>,
}

#[derive(Deserialize)]
struct Pattern {
    pattern: String,
    matches: Vec<String>,
}

#[derive(Deserialize)]
struct Hash {
    text: String,
    hash: String,
}

fn select(paths: &[String], matches: impl Fn(&str) -> bool) -> Vec<String> {
    paths.iter().filter(|path| matches(path)).cloned().collect()
}

#[test]
fn decides_which_paths_sync_like_typescript() {
    let rules: Rules = fixture("typescript/rules.json");
    for case in rules.preferences {
        assert_eq!(case.preferences.clone().normalized(), case.normalized);
        let compiled = SyncRules::new(case.preferences);
        let ignored = select(&rules.paths, |path| compiled.ignores_file(path));
        assert_eq!(ignored, case.ignored);
        let skipped = select(&rules.paths, |path| compiled.skips_folder(path));
        assert_eq!(skipped, case.skipped);
    }
}

#[test]
fn matches_patterns_like_typescript() {
    let rules: Rules = fixture("typescript/rules.json");
    for Pattern { pattern, matches } in rules.patterns {
        let ours = select(&rules.paths, |path| {
            crate::rules::pattern_matches(&pattern, path)
        });
        assert_eq!(ours, matches, "{pattern:?}");
    }
}

#[test]
fn hashes_content_like_typescript() {
    let rules: Rules = fixture("typescript/rules.json");
    for Hash { text, hash } in rules.hashes {
        assert_eq!(ContentHash::of(text.as_bytes()).to_string(), hash);
        assert_eq!(hash.parse(), Ok(ContentHash::of(text.as_bytes())));
        assert!(hash.to_uppercase().parse::<ContentHash>().is_err());
        assert!(hash[1..].parse::<ContentHash>().is_err());
    }
}

#[test]
fn what_is_excluded_stays_so_with_its_comments_and_after_a_move() {
    let mut preferences = SyncPreferences::default();
    preferences.exclude("Plan.md", false);
    preferences.exclude("Work/Private", true);
    let ignored = |preferences: &SyncPreferences, path: &str| {
        SyncRules::new(preferences.clone()).ignores_file(path)
    };
    for path in [
        "Plan.md",
        ".pitaya/comments/Plan.md.json",
        "Work/Private/a.md",
        ".pitaya/comments/Work/Private/a.md.json",
    ] {
        assert!(ignored(&preferences, path), "{path}");
    }
    for path in [
        "Work/Plan.md",
        "Work/Private 2/a.md",
        ".pitaya/comments/Work/Plan.md.json",
    ] {
        assert!(!ignored(&preferences, path), "{path}");
    }

    assert!(preferences.follow_move("Work", "Old", []));
    assert!(!preferences.follow_move("Plan", "Old", []));
    assert!(ignored(&preferences, "Old/Private/a.md"));
    assert!(!ignored(&preferences, "Work/Private/a.md"));
    preferences.include("Old/Private");
    assert!(!ignored(&preferences, "Old/Private/a.md"));
}

#[test]
fn conversations_with_pip_stay_on_this_computer() {
    let rules = SyncRules::new(SyncPreferences::default());
    assert!(rules.ignores_file(".pitaya/agent/threads/a.json"));
}

#[test]
fn an_excluded_item_that_is_renamed_stays_excluded() {
    let ignored = |preferences: &SyncPreferences, path: &str| {
        SyncRules::new(preferences.clone()).ignores_file(path)
    };
    let mut preferences = SyncPreferences {
        excluded_paths: vec!["Private".to_owned(), "!Private/open.md".to_owned()],
        ..SyncPreferences::default()
    };
    let inside = [("", true), ("/open.md", false), ("/a.md", false)];
    assert!(preferences.follow_move("Private", "Diary", inside));
    assert!(ignored(&preferences, "Diary/a.md"));
    assert!(!ignored(&preferences, "Diary/open.md"));
    assert!(!preferences.follow_move("Diary/a.md", "a.md", [("", false)]));
    assert!(!ignored(&preferences, "a.md"));

    let mut accented = SyncPreferences::default();
    accented.exclude("Cafe\u{301}.md", false);
    assert!(ignored(&accented, "Caf\u{e9}.md"));
    accented.include("Caf\u{e9}.md");
    assert_eq!(accented, SyncPreferences::default());
}

#[test]
fn a_written_name_becomes_a_pattern() {
    let pattern = |name| SyncPreferences::pattern_for(name);
    assert_eq!(pattern(" *.mov ").as_deref(), Some("*.mov"));
    assert_eq!(pattern("Work/Private").as_deref(), Some("/Work/Private/"));
    assert_eq!(pattern("Private").as_deref(), Some("Private"));
    assert_eq!(pattern("# Private"), None);
    assert_eq!(pattern("/"), None);
    let path = |pattern| SyncPreferences::path_in(pattern);
    assert_eq!(path("/Work/Private/").as_deref(), Some("Work/Private"));
    assert_eq!(path("/Work/*.mov"), None);
    assert_eq!(path("Private"), None);
}
