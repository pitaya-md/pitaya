#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    str,
    sync::Mutex,
};

use pretty_assertions::assert_eq;
use proptest::{prelude::*, sample::Index};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use base64ct::{Base64, Encoding};
use merge::{
    AmbiguousMarkers, ConflictSide, LastWord, Merge, common_start, has_conflict_markers,
    merge_additions, merge_all_additions, merge_around_conflicts, merge_file, merge_into_older,
    merge_json, merge_markdown, take_conflict_side, take_decisions,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    markdown: Vec<Markdown>,
    json: Vec<JsonCase>,
    markers: Vec<Markers>,
    files: Vec<File>,
    not_text: Vec<File>,
}

#[derive(Debug, Deserialize)]
struct Markdown {
    ancestor: String,
    local: String,
    remote: String,
    kind: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct JsonCase {
    ancestor: String,
    local: String,
    remote: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct Markers {
    text: String,
    marked: bool,
    local: Option<String>,
    remote: Option<String>,
}

#[derive(Debug, Deserialize)]
struct File {
    #[serde(default)]
    path: String,
    ancestor: Option<String>,
    local: String,
    remote: String,
    kind: String,
    content: String,
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/sync")
        .join(name)
}

fn fixture<T: DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fs::read(fixture_path(name)).unwrap()).unwrap()
}

fn base64(encoded: &str) -> Vec<u8> {
    Base64::decode_vec(encoded).unwrap()
}

fn parts<'a>(merge: &'a Merge<'_>) -> (bool, &'a str) {
    let (conflict, content) = match merge {
        Merge::Clean(content) => (false, content.as_ref()),
        Merge::Conflict(content) => (true, content.as_slice()),
    };
    (conflict, str::from_utf8(content).unwrap())
}

fn merge_text(ancestor: &str, local: &str, remote: &str) -> (bool, String) {
    let merge = merge_markdown(ancestor.as_bytes(), local.as_bytes(), remote.as_bytes());
    let (conflict, content) = parts(&merge);
    (conflict, content.to_owned())
}

fn merge_json_text(ancestor: &str, local: &str, remote: &str) -> Option<String> {
    merge_json(ancestor.as_bytes(), local.as_bytes(), remote.as_bytes())
        .ok()
        .map(|merged| String::from_utf8(merged).unwrap())
}

fn take(text: &str, side: ConflictSide) -> Result<String, AmbiguousMarkers> {
    take_conflict_side(text.as_bytes(), side).map(|kept| String::from_utf8(kept).unwrap())
}

#[test]
fn merges_markdown_like_typescript() {
    for case in fixture::<Fixture>("typescript/merge.json").markdown {
        let merged = merge_text(&case.ancestor, &case.local, &case.remote);
        assert_eq!(
            merged,
            (case.kind == "conflicts", case.content.clone()),
            "{case:?}"
        );
    }
}

#[test]
fn merges_json_like_typescript() {
    for case in fixture::<Fixture>("typescript/merge.json").json {
        let merged = merge_json_text(&case.ancestor, &case.local, &case.remote);
        assert_eq!(merged.as_ref(), Some(&case.content), "{case:?}");
    }
}

#[test]
fn deleted_json_keys_come_back_only_when_the_other_side_changed_them() {
    let merged = |local, remote| merge_json_text(r#"{"a":{"x":1,"y":1},"b":1}"#, local, remote);
    let without_a = Some("{\n  \"b\": 2\n}\n".to_owned());
    assert_eq!(
        merged(r#"{"b":1}"#, r#"{"a":{"x":1,"y":1},"b":2}"#),
        without_a
    );
    assert_eq!(
        merged(r#"{"a":{"y":1,"x":1},"b":1}"#, r#"{"b":2}"#),
        without_a
    );
    assert_eq!(
        merged(r#"{"b":2}"#, r#"{"b":3}"#).unwrap(),
        "{\n  \"b\": 3\n}\n"
    );
    let kept = "{\n  \"a\": 2,\n  \"b\": 2\n}\n";
    assert_eq!(merged(r#"{"a":2,"b":1}"#, r#"{"b":2}"#).unwrap(), kept);
    assert_eq!(merged(r#"{"b":2}"#, r#"{"a":2,"b":1}"#).unwrap(), kept);
}

#[test]
fn reads_conflict_markers_like_typescript() {
    for case in fixture::<Fixture>("typescript/merge.json").markers {
        assert_eq!(has_conflict_markers(case.text.as_bytes()), case.marked);
        assert_eq!(take(&case.text, ConflictSide::Local).ok(), case.local);
        assert_eq!(take(&case.text, ConflictSide::Remote).ok(), case.remote);
    }
}

#[test]
fn a_heading_underline_inside_a_conflict_is_reported_instead_of_losing_text() {
    let (conflict, text) = merge_text("Title\n", "Local\n=======\nmine\n", "Remote\n");
    assert!(conflict);
    assert_eq!(take(&text, ConflictSide::Local), Err(AmbiguousMarkers));
    assert_eq!(take(&text, ConflictSide::Remote), Err(AmbiguousMarkers));
}

#[test]
fn chooses_the_merge_for_each_kind_of_file_like_typescript() {
    for case in fixture::<Fixture>("typescript/merge.json").files {
        let ancestor = case.ancestor.as_deref().map(str::as_bytes);
        let merge = merge_file(
            &case.path,
            ancestor,
            case.local.as_bytes(),
            case.remote.as_bytes(),
        );
        let is_conflict = case.kind == "conflict";
        assert_eq!(
            parts(&merge),
            (is_conflict, case.content.as_str()),
            "{case:?}"
        );
    }
}

#[test]
fn files_that_are_not_text_become_conflicts_that_keep_the_local_bytes() {
    for case in fixture::<Fixture>("typescript/merge.json").not_text {
        let ancestor = base64(case.ancestor.as_deref().unwrap());
        let (local, remote) = (base64(&case.local), base64(&case.remote));
        let merge = merge_file("note.md", Some(&ancestor), &local, &remote);
        assert_eq!(case.kind, "conflict");
        assert_eq!(merge, Merge::Conflict(base64(&case.content)));
    }
}

fn numbered(lines: usize, change: impl Fn(usize) -> bool, mark: &str) -> String {
    (0..lines)
        .map(|line| match change(line) {
            true => format!("line {line} {mark}\n"),
            false => format!("line {line}\n"),
        })
        .collect()
}

#[test]
fn long_notes_merge_without_duplicated_lines() {
    let (conflict, merged) = merge_text(
        &numbered(50_000, |_| false, ""),
        &numbered(50_000, |line| line == 10, "edited"),
        &numbered(50_000, |line| line == 45_000, "edited"),
    );
    assert!(!conflict);
    assert_eq!(merged.lines().count(), 50_000);
    assert!(merged.contains("line 10 edited\n") && merged.contains("line 45000 edited\n"));
}

const LINES: [&str; 12] = [
    "",
    "",
    "a",
    "b",
    "c",
    "d",
    "# Title",
    "- item",
    "long line of text",
    "ção 🔋",
    "\r",
    "e",
];

#[derive(Clone, Debug)]
enum LineEdit {
    Remove(Index, usize),
    Insert(Index, Vec<&'static str>),
    Move(Index, Index, usize),
    Duplicate(Index, usize),
}

fn lines(max: usize) -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(LINES.to_vec()), 0..max)
}

fn line_edit() -> impl Strategy<Value = LineEdit> {
    let index = any::<Index>;
    prop_oneof![
        (index(), 1..6_usize).prop_map(|(at, len)| LineEdit::Remove(at, len)),
        (index(), lines(5)).prop_map(|(at, lines)| LineEdit::Insert(at, lines)),
        (index(), index(), 1..6_usize).prop_map(|(from, to, len)| LineEdit::Move(from, to, len)),
        (index(), 1..6_usize).prop_map(|(at, len)| LineEdit::Duplicate(at, len)),
    ]
}

fn apply_edits(base: &[&'static str], edits: &[LineEdit], ends_line: bool) -> String {
    let mut lines = base.to_vec();
    for edit in edits {
        let at = |index: &Index, len: usize| index.index(len + 1);
        match edit {
            LineEdit::Remove(index, len) => {
                let start = at(index, lines.len());
                lines.drain(start..lines.len().min(start + len));
            }
            LineEdit::Insert(index, added) => {
                let start = at(index, lines.len());
                lines.splice(start..start, added.iter().copied());
            }
            LineEdit::Move(from, to, len) => {
                let start = at(from, lines.len());
                let moved: Vec<_> = lines.drain(start..lines.len().min(start + len)).collect();
                let target = at(to, lines.len());
                lines.splice(target..target, moved);
            }
            LineEdit::Duplicate(index, len) => {
                let start = at(index, lines.len());
                let copied = lines[start..lines.len().min(start + len)].to_vec();
                lines.splice(start..start, copied);
            }
        }
    }
    let mut text = lines.join("\n");
    if ends_line && !text.is_empty() {
        text.push('\n');
    }
    text
}

fn versions(max_lines: usize) -> impl Strategy<Value = [String; 3]> {
    let edits = || prop::collection::vec(line_edit(), 0..6);
    let ends = prop::array::uniform3(prop::bool::weighted(0.8));
    (lines(max_lines), edits(), edits(), ends).prop_map(|(base, local, remote, ends)| {
        [
            apply_edits(&base, &[], ends[0]),
            apply_edits(&base, &local, ends[1]),
            apply_edits(&base, &remote, ends[2]),
        ]
    })
}

/// Versions where each side also adds lines that no other version has.
fn versions_with_own_lines(max_lines: usize) -> impl Strategy<Value = [String; 3]> {
    let own = |side: &'static [&'static str]| {
        let edit = prop_oneof![
            line_edit(),
            (any::<Index>(), prop::sample::subsequence(side, 1..3))
                .prop_map(|(at, lines)| LineEdit::Insert(at, lines)),
        ];
        prop::collection::vec(edit, 0..6)
    };
    let ends = prop::array::uniform3(any::<bool>());
    let local = own(&["local 1", "local 2", "local 3"]);
    let remote = own(&["remote 1", "remote 2", "remote 3"]);
    (lines(max_lines), local, remote, ends).prop_map(|(base, local, remote, ends)| {
        [
            apply_edits(&base, &[], ends[0]),
            apply_edits(&base, &local, ends[1]),
            apply_edits(&base, &remote, ends[2]),
        ]
    })
}

/// Texts with little in common, which take the diff down its longest paths.
fn unrelated_versions(max_lines: usize) -> impl Strategy<Value = [String; 3]> {
    prop::array::uniform3(lines(max_lines)).prop_map(|texts| texts.map(|text| text.join("\n")))
}

fn json_value() -> impl Strategy<Value = Value> {
    let key = || prop::sample::select(vec!["a", "b", "10", "9", "01", "4294967295", "ção"]);
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        (-1000..1000_i32).prop_map(|value| Value::from(f64::from(value) / 8.0)),
        ".*".prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 5, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map(key().prop_map(str::to_owned), inner, 0..6)
                .prop_map(|members| Value::Object(members.into_iter().collect())),
        ]
    })
}

fn json_object() -> impl Strategy<Value = Value> {
    let key = prop::sample::select(vec!["a", "b", "10", "9", "nested"]);
    prop::collection::btree_map(key.prop_map(str::to_owned), json_value(), 0..6)
        .prop_map(|members| Value::Object(members.into_iter().collect()))
}

proptest! {
    #[test]
    fn merging_keeps_a_change_made_on_one_side_only([ancestor, changed, _] in versions(20)) {
        let expected = (false, changed.clone());
        prop_assert_eq!(&merge_text(&ancestor, &changed, &ancestor), &expected);
        prop_assert_eq!(&merge_text(&ancestor, &ancestor, &changed), &expected);
        prop_assert_eq!(&merge_text(&ancestor, &changed, &changed), &expected);
    }

    #[test]
    fn merging_keeps_every_line_that_only_one_side_added(
        [ancestor, local, remote] in versions_with_own_lines(12)
    ) {
        let (_, merged) = merge_text(&ancestor, &local, &remote);
        let merged: Vec<_> = merged.split('\n').collect();
        for line in local.split('\n').chain(remote.split('\n')) {
            let is_own = line.starts_with("local ") || line.starts_with("remote ");
            prop_assert!(!is_own || merged.contains(&line), "lost {:?}", line);
        }
    }

    #[test]
    fn conflicts_split_back_into_two_sides([ancestor, local, remote] in versions(20)) {
        let (conflict, content) = merge_text(&ancestor, &local, &remote);
        prop_assert_eq!(has_conflict_markers(content.as_bytes()), conflict);
        for side in [ConflictSide::Local, ConflictSide::Remote] {
            let kept = take(&content, side).unwrap();
            prop_assert!(!has_conflict_markers(kept.as_bytes()));
            if !conflict {
                prop_assert_eq!(&kept, &content);
            }
        }
    }
}

/// The TypeScript merge, running in a Bun process.
struct Oracle {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Oracle {
    fn start() -> Mutex<Self> {
        let mut process = Command::new("bun")
            .arg(fixture_path("merge-oracle.ts"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Mutex::new(Self {
            process,
            input,
            output,
        })
    }

    fn ask(&mut self, kind: &str, texts: &[&str]) -> Value {
        writeln!(self.input, "{}", json!([kind, texts])).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

#[test]
#[ignore = "needs Bun and node_modules; run with `cargo test -p merge -- --ignored`"]
fn merges_random_edits_like_the_running_typescript_code() {
    let oracle = Oracle::start();
    let config = |cases| ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let check = |[ancestor, local, remote]: [&str; 3]| {
        let theirs = oracle
            .lock()
            .unwrap()
            .ask("markdown", &[ancestor, local, remote]);
        let (conflict, content) = merge_text(ancestor, local, remote);
        let kind = if conflict { "conflicts" } else { "clean" };
        prop_assert_eq!(json!({ "kind": kind, "content": content }), theirs);
        Ok(())
    };
    for (max_lines, cases) in [(6, 30_000), (30, 30_000), (400, 2_000)] {
        proptest!(config(cases), |(texts in versions(max_lines))| {
            check(texts.each_ref().map(String::as_str))?;
        });
        proptest!(config(cases), |(texts in unrelated_versions(max_lines))| {
            check(texts.each_ref().map(String::as_str))?;
        });
    }
    for lines in (3_000..12_000).step_by(1_500) {
        let every_other = |mark| numbered(lines, |line| line % 2 == 0, mark);
        let texts = [every_other(""), every_other("local"), every_other("remote")];
        check(texts.each_ref().map(String::as_str)).unwrap();

        let repeated = |lines: usize, end: &str| format!("{end}{}{end}", "x\ny\n".repeat(lines));
        let texts = [
            repeated(lines, ""),
            repeated(lines - 250, "local\n"),
            repeated(lines - 150, "remote\n"),
        ];
        check(texts.each_ref().map(String::as_str)).unwrap();
    }
    let marker_lines = ["<<<<<<< LOCAL", "=======", ">>>>>>> REMOTE", "a", "b"];
    let marked = prop::collection::vec(prop::sample::select(marker_lines.to_vec()), 0..12);
    proptest!(config(20_000), |(lines in marked)| {
        let text = lines.join("\n");
        let sides = [ConflictSide::Local, ConflictSide::Remote].map(|side| take(&text, side).ok());
        prop_assert_eq!(json!(sides), oracle.lock().unwrap().ask("markers", &[&text]));
    });
    proptest!(config(30_000), |(
        [ancestor, local, remote] in prop::array::uniform3(prop_oneof![json_object(), json_value()])
    )| {
        let texts = [ancestor, local, remote].map(|value| value.to_string());
        let [ancestor, local, remote] = texts.each_ref().map(String::as_str);
        let theirs = oracle.lock().unwrap().ask("json", &[ancestor, local, remote]);
        let ours = merge_json_text(ancestor, local, remote);
        prop_assert_eq!(json!({ "kind": "clean", "content": ours }), theirs);
    });
}

#[test]
fn a_guessed_start_loses_no_words_of_either_side() {
    let ours = "# Plan\none two three\nkept\nours\n";
    let start = |theirs: &str| {
        let start = common_start(
            ours.as_bytes(),
            theirs.as_bytes(),
            LastWord::Unfinished,
            |word| word == b"gone",
            |_| false,
            |_| None,
        );
        String::from_utf8(start).unwrap()
    };
    assert_eq!(start("# Plan\none two three four\nkept\nours\n"), ours);
    let deleted = "# Plan\none two gone three\nkept\nours\n";
    assert_eq!(start(deleted), deleted);
    let older = "# Plan\none two\nkept\nours\n";
    assert_eq!(start(older), older);
    let neighbors = "# Plan\none two\nkept too\nours\n";
    assert_eq!(start(neighbors), "# Plan\none two\nkept\nours\n");
    let unlike = "# Plan\none two three\nkept\ntheirs\n";
    assert_eq!(start(unlike), "# Plan\none two three\nkept\n");
}

#[test]
fn a_line_that_was_sent_before_and_is_gone_was_deleted() {
    let ours = "# Plan\nsent\nours\n";
    let theirs = "# Plan\ninstead\n";
    let is_known = |line: &[u8]| line == b"sent\n";
    let last = LastWord::Unfinished;
    let start = common_start(
        ours.as_bytes(),
        theirs.as_bytes(),
        last,
        |_| false,
        is_known,
        |_| None,
    );
    assert_eq!(String::from_utf8(start).unwrap(), "# Plan\nsent\n");
}

#[test]
fn a_line_that_was_here_before_is_nothing_new_there() {
    let ours = "# Plan\ninstead\nours\n";
    let theirs = "# Plan\ndeleted\ntheirs\nours\n";
    let start = common_start(
        ours.as_bytes(),
        theirs.as_bytes(),
        LastWord::Unfinished,
        |_| false,
        |_| false,
        |line| (line == b"deleted\n").then_some(true),
    );
    assert_eq!(String::from_utf8(start).unwrap(), "# Plan\ndeleted\nours\n");
}

#[test]
fn a_line_that_goes_on_there_is_not_also_gone_here() {
    let ours = "# Plan\n\nword3\nlast\n";
    let theirs = "# Plan\nword3\n\nword37\nlast\n";
    let start = common_start(
        ours.as_bytes(),
        theirs.as_bytes(),
        LastWord::Unfinished,
        |word| word == b"word3",
        |_| false,
        |_| None,
    );
    let merged = merge_markdown(&start, ours.as_bytes(), theirs.as_bytes());
    let Merge::Clean(merged) = merged else {
        panic!("a conflict");
    };
    assert_eq!(String::from_utf8(merged.into_owned()).unwrap(), theirs);
}

#[test]
fn a_deleted_line_that_was_there_twice_does_not_come_back() {
    let ancestor = b"same\nsame\nsit here\n";
    let earlier = b"same\nnew\n";
    let later = b"sit\nsame\nsame\nnew\n";
    for (local, remote) in [(&earlier[..], &later[..]), (later, earlier)] {
        let merged = merge_additions(ancestor, local, remote, LastWord::Whole);
        assert!(matches!(merged, Merge::Conflict(_)), "{merged:?}");
    }
}

#[test]
fn a_side_that_has_the_additions_of_the_other_is_no_conflict() {
    let merge = |local: &str, remote: &str| {
        let ancestor = "teh start\n\nend\n";
        let merged = merge_additions(
            ancestor.as_bytes(),
            local.as_bytes(),
            remote.as_bytes(),
            LastWord::Whole,
        );
        match merged {
            Merge::Clean(text) => Some(String::from_utf8(text.into_owned()).unwrap()),
            Merge::Conflict(_) => None,
        }
    };
    let one = "the start here now\n\nend\nmore\n";
    let other = "the start here\n\nend\nmore\nand more\n";
    let both = "the start here now\n\nend\nmore\nand more\n";
    assert_eq!(merge(one, other).as_deref(), Some(both));
    assert_eq!(merge(other, one).as_deref(), Some(both));
    assert_eq!(
        merge("teh start\n\nend mine\n", "teh start\n\nend theirs\n"),
        None
    );
    assert_eq!(merge("teh\n\nend\n", "teh start here\n\nend\n"), None);
    let earlier = "new line\n\nend\n";
    let later = "here is the start of another one\nnew line\n\nend\n";
    assert_eq!(merge(earlier, later).as_deref(), Some(later));
    assert_eq!(merge(later, earlier).as_deref(), Some(later));
    assert_eq!(
        merge("teh start\n\nend\nbuy 3\n", "teh start\n\nend\nbuy 30\n"),
        None
    );
}

#[test]
fn a_line_beside_an_open_conflict_does_not_come_in_twice() {
    let local = "first\n<<<<<<< LOCAL\nmine\n=======\ntheirs\n>>>>>>> REMOTE\nlast\n";
    let around = |ancestor: &str, local: &str, remote: &str| {
        let texts = [ancestor, local, remote].map(str::as_bytes);
        merge_around_conflicts(texts[0], texts[1], texts[2], LastWord::Unfinished).unwrap()
    };

    let remote = "first\n\ntheirs\nlast\n";
    let merged = around("first\n\nold\n\nlast\n", local, remote);
    assert_eq!(String::from_utf8(merged.text).unwrap(), local);
    assert_eq!(String::from_utf8(merged.sent).unwrap(), remote);
    assert!(merged.start.is_some());

    let typed = format!("{local}typed\n");
    let merged = around("first\n\nlast\n", &typed, "first\n\nlast\n");
    assert_eq!(String::from_utf8(merged.text).unwrap(), typed);
    let sent = String::from_utf8(merged.sent).unwrap();
    assert_eq!(sent, "first\n\nlast\ntyped\n");
}

#[test]
fn a_line_that_an_open_conflict_still_shows_is_not_deleted() {
    let open = "<<<<<<< LOCAL\nmine\n=======\nfirst\nlast\ntheirs\n>>>>>>> REMOTE\n";
    let local = format!("{open}last\ntyped\n");
    let shared = b"first\nlast\ntheirs\n";
    let merged =
        merge_around_conflicts(shared, local.as_bytes(), shared, LastWord::Unfinished).unwrap();

    assert_eq!(String::from_utf8(merged.text).unwrap(), local);
    let sent = String::from_utf8(merged.sent).unwrap();
    assert_eq!(sent, "first\nlast\ntheirs\ntyped\n");
}

#[test]
fn a_repeated_line_decides_no_conflict() {
    let open = "first\n<<<<<<< LOCAL\nagain\n=======\n\ntheirs\n>>>>>>> REMOTE\nlast\n";
    let there = b"first\nagain\n\ntheirs\nlast\n";
    let elsewhere = b"first\nagain\n\nmiddle\n\nlast\ntheirs\n";
    let twice = b"first\nagain\nnew\ntheirs\nlast\n";
    let open_after_one = format!("again\n{open}");
    let decided = |local: &str, remote: &[u8]| take_decisions(remote, local.as_bytes(), remote);
    assert_eq!(decided(open, there).as_deref(), Some(&there[..]));
    assert_eq!(decided(open, elsewhere), None);
    assert_eq!(decided(&open_after_one, twice), None);
}

#[test]
fn a_moved_line_is_not_the_beginning_of_a_new_one() {
    let merged = merge_additions(
        b"top\n\nan\nlast\n",
        b"top\nand more\n\nan\nmine\nlast\n",
        b"top\nnew\nan\n\nlast\n",
        LastWord::Unfinished,
    );
    let text = match merged {
        Merge::Clean(text) => text.into_owned(),
        Merge::Conflict(text) => text,
    };
    let text = String::from_utf8(text).unwrap();
    for line in ["and more", "an", "mine", "new"] {
        assert!(
            text.lines().any(|other| other == line),
            "{line} is not in {text}"
        );
    }
}

#[test]
fn news_comes_in_around_a_conflict_that_waits() {
    let ancestor = "first\n\ntheirs\n\nlast\n";
    let conflict = "<<<<<<< LOCAL\nmine\n=======\ntheirs\n>>>>>>> REMOTE\n";
    let local = format!("first\n\n{conflict}\nlast\ntyped here\n");
    let around = |remote: &str| {
        let merged = merge_around_conflicts(
            ancestor.as_bytes(),
            local.as_bytes(),
            remote.as_bytes(),
            LastWord::Unfinished,
        );
        let merged = merged.unwrap();
        let start = merged.start.map(|start| String::from_utf8(start).unwrap());
        (String::from_utf8(merged.text).unwrap(), start)
    };

    let (text, start) = around("added\nfirst, new\n\ntheirs\n\nlast\n");
    let merged = format!("added\nfirst, new\n\n{conflict}\nlast\ntyped here\n");
    assert_eq!((text, start), (merged, None));

    let (text, start) = around("first\n\ntheirs\n\nlast\nadded\n");
    let contested = "<<<<<<< LOCAL\ntyped here\n=======\nadded\n>>>>>>> REMOTE\n";
    let merged = format!("first\n\n{conflict}\nlast\n{contested}");
    assert_eq!((text, start), (merged, None));

    // Repeated lines cannot tell where they belong, but nothing of them may get lost.
    let block = "- a\n- b\n\n";
    let ancestor = format!("{block}{block}");
    let local = format!("mine\n{block}<<<<<<< LOCAL\n- c\n=======\n- a\n- b\n>>>>>>> REMOTE\n\n");
    let remote = format!("{block}- a\n- new\n- b\n\n{block}");
    let last = LastWord::Unfinished;
    let merge = |local: &str, remote: &str| {
        merge_around_conflicts(
            ancestor.as_bytes(),
            local.as_bytes(),
            remote.as_bytes(),
            last,
        )
    };
    let merged = merge(&local, &remote).unwrap();
    assert_eq!(merged.sent, format!("mine\n{remote}").into_bytes());
    let text = [merged.text, merged.sent_start.unwrap_or(merged.sent)];
    let [has_it, counts_as_known] =
        text.map(|text| String::from_utf8(text).unwrap().contains("new"));
    assert_eq!(has_it, counts_as_known);

    // What changed at the place of the conflict waits, and is still a change after it.
    let (text, start) = around("first, new\n\ntheirs too\n\nlast\n");
    let merged = format!("first, new\n\n{conflict}\nlast\ntyped here\n");
    let from = "first, new\n\ntheirs\n\nlast\n".to_owned();
    assert_eq!((text, start), (merged, Some(from)));

    let open = b"<<<<<<< LOCAL\nmine\n=======\ntheirs\n";
    let last = LastWord::Whole;
    assert_eq!(
        merge_around_conflicts(b"theirs\n", open, b"new\n", last),
        None
    );
}

#[test]
fn what_is_written_beside_lines_that_the_other_text_lacks_stays() {
    let merged = |known: &str, typed: &str, remote: &str| match merge_into_older(
        known.as_bytes(),
        typed.as_bytes(),
        remote.as_bytes(),
    ) {
        Merge::Clean(merged) => String::from_utf8(merged.into_owned()).ok(),
        Merge::Conflict(_) => None,
    };
    let typed = "one\nbetween\ntwo\nthree\n";
    assert_eq!(merged("one\ntwo\nthr", typed, "one\n").unwrap(), typed);
    let repeated = "one\n- [ ]\n- [ ]\n";
    assert_eq!(merged("one\n- [ ]\n", repeated, "one\n").unwrap(), repeated);
    let edited = "one more\ntwo more\n";
    assert_eq!(merged("one\ntwo\n", edited, "one\n").unwrap(), edited);
    assert_eq!(merged("one\ntwo\n", "three\n", "one\n"), None);
    assert_eq!(merged("one\n", "one two\n", "one three\n"), None);
}

#[test]
fn additions_at_the_same_place_both_stay() {
    let merged = |local: &str, remote: &str| {
        let ancestor = b"one\nlast\n";
        let last = LastWord::Unfinished;
        match merge_all_additions(ancestor, local.as_bytes(), remote.as_bytes(), last) {
            Merge::Clean(merged) => String::from_utf8(merged.into_owned()).ok(),
            Merge::Conflict(_) => None,
        }
    };
    let both = merged("one\nnow\nlast\n", "one\nbefore\ntwo\nlast\n");
    assert_eq!(both.unwrap(), "one\nbefore\ntwo\nnow\nlast\n");
    assert_eq!(merged("one\nfour\n", "one\nfive\n"), None);
}
