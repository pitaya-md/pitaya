use markdown::{
    Frontmatter, PatchError, PropertyChange, Value, create_frontmatter, patch_frontmatter,
    remove_frontmatter,
};
use pretty_assertions::assert_eq;
use proptest::prelude::*;

fn set(key: &str, value: Value) -> PropertyChange {
    PropertyChange::Set {
        key: key.to_owned(),
        value,
    }
}

fn remove(key: &str) -> PropertyChange {
    PropertyChange::Remove {
        key: key.to_owned(),
    }
}

fn rename(from: &str, to: &str) -> PropertyChange {
    PropertyChange::Rename {
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

fn move_to(key: &str, index: usize) -> PropertyChange {
    PropertyChange::Move {
        key: key.to_owned(),
        index,
    }
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn list(items: &[&str]) -> Value {
    Value::List(items.iter().map(|item| text(item)).collect())
}

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    )
}

fn changed(source: &str, changes: &[PropertyChange]) -> String {
    patch_frontmatter(source, changes)
        .unwrap_or_else(|error| panic!("{error} for {source:?} with {changes:?}"))
        .apply(source)
}

/// Checks a change to the YAML of a note, without its marker lines.
#[track_caller]
fn check(yaml: &str, change: PropertyChange, expected: &str) {
    let source = format!("---\n{yaml}---\nBody\n");
    let expected = format!("---\n{expected}---\nBody\n");
    assert_eq!(changed(&source, std::slice::from_ref(&change)), expected);
    let windows = source.replace('\n', "\r\n");
    assert_eq!(changed(&windows, &[change]), expected.replace('\n', "\r\n"));
}

#[test]
fn sets_a_scalar_and_keeps_its_spelling() {
    let new = || set("a", text("new"));
    check(
        "# top\na:   old   # why\n\nb: 1\n",
        new(),
        "# top\na:   new   # why\n\nb: 1\n",
    );
    check("a: 'old' # why\n", new(), "a: 'new' # why\n");
    check("\"a\" : \"old\" # why\n", new(), "\"a\" : \"new\" # why\n");
    check("a: 'old'\n", set("a", text("it's")), "a: 'it''s'\n");
    check("a: \"old\"\n", set("a", text("x\ty")), "a: \"x\\ty\"\n");
    check("a: 'old'\n", set("a", Value::Integer(5)), "a: 5\n");
    check("a:\nb: 1\n", new(), "a: new\nb: 1\n");
    check("a: # why\nb: 1\n", new(), "a: new # why\nb: 1\n");
    check("a:\n  old # why\nb: 1\n", new(), "a: new # why\nb: 1\n");
    check("a: one\n  two # why\nb: 1\n", new(), "a: new # why\nb: 1\n");
    check("a: !!str 5\n", new(), "a: new\n");
}

#[test]
fn quotes_only_what_yaml_would_misread() {
    let cases = [
        ("plain words", "plain words"),
        ("[[Note]]", "\"[[Note]]\""),
        ("true", "\"true\""),
        ("12", "\"12\""),
        ("0x1F", "\"0x1F\""),
        ("1e3", "\"1e3\""),
        ("null", "\"null\""),
        ("", "\"\""),
        ("a: b", "\"a: b\""),
        ("a #b", "\"a #b\""),
        ("a#b", "a#b"),
        ("- a", "\"- a\""),
        ("-a", "-a"),
        ("say \"hi\": x", "'say \"hi\": x'"),
        ("2026-10-11", "2026-10-11"),
        ("yes", "yes"),
        ("tab\u{7}", "\"tab\\a\""),
    ];
    for (value, spelled) in cases {
        check("", set("a", text(value)), &format!("a: {spelled}\n"));
    }
}

#[test]
fn edits_lists_item_by_item() {
    let yaml = "tags: [a, 'b' , c] # flow\nb: 1\n";
    check(
        yaml,
        set("tags", list(&["a", "c"])),
        "tags: [a, c] # flow\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["a", "b"])),
        "tags: [a, 'b'] # flow\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["a", "x", "c"])),
        "tags: [a, 'x' , c] # flow\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["a", "b", "c", "d"])),
        "tags: [a, 'b' , c, d] # flow\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["z", "a", "b", "c"])),
        "tags: [z, a, 'b' , c] # flow\nb: 1\n",
    );
    check(
        yaml,
        set("tags", Value::List(Vec::new())),
        "tags: [] # flow\nb: 1\n",
    );

    let yaml = "tags:\n- a # first\n# between\n- 'b'\n- c\nb: 1\n";
    check(
        yaml,
        set("tags", list(&["a", "c"])),
        "tags:\n- a # first\n# between\n- c\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["b", "c"])),
        "tags:\n# between\n- 'b'\n- c\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["a", "b", "c", "d"])),
        "tags:\n- a # first\n# between\n- 'b'\n- c\n- d\nb: 1\n",
    );
    check(
        yaml,
        set("tags", list(&["z", "a", "b", "c"])),
        "tags:\n- z\n- a # first\n# between\n- 'b'\n- c\nb: 1\n",
    );
    check(
        "tags: [] # none\n",
        set("tags", list(&["a"])),
        "tags: # none\n  - a\n",
    );
    check(
        "tags: a # one\n",
        set("tags", list(&["a"])),
        "tags: # one\n  - a\n",
    );
}

#[test]
fn edits_only_the_changed_part_of_a_nested_value() {
    let yaml = "\
database: # views
  version: 1
  views:
    # the main one
    - id: table
      type: table # do not touch
      name: 'Table'
      future: { x: [1, 2] }
    - id: board
      type: board
      name: Board
";
    let view = |id: &str, name: &str, extra: &[(&str, Value)]| {
        let mut entries = vec![("id", text(id)), ("type", text(id)), ("name", text(name))];
        entries.extend_from_slice(extra);
        map(&entries)
    };
    let numbers = Value::List(vec![Value::Integer(1), Value::Integer(2)]);
    let future = ("future", map(&[("x", numbers)]));
    let database = |views: Vec<Value>| {
        let entries = [
            ("version", Value::Integer(1)),
            ("views", Value::List(views)),
        ];
        set("database", map(&entries))
    };
    let main = view("table", "All", &[("group", text("status")), future.clone()]);
    check(
        yaml,
        database(vec![main, view("board", "Board", &[])]),
        &yaml.replace("name: 'Table'\n", "name: 'All'\n      group: status\n"),
    );
    let main = || view("table", "Table", std::slice::from_ref(&future));
    check(
        yaml,
        database(vec![main()]),
        &yaml.replace(
            "    - id: board\n      type: board\n      name: Board\n",
            "",
        ),
    );
    check(
        yaml,
        database(vec![view("board", "Board", &[])]),
        "\
database: # views
  version: 1
  views:
    # the main one
    - id: board
      type: board
      name: Board
",
    );
}

#[test]
fn removes_a_property_and_keeps_every_comment() {
    let yaml = "# one\na: 1 # own\n# two\nb:\n  - x\n\nc: 3\n";
    check(yaml, remove("a"), "# one\n# two\nb:\n  - x\n\nc: 3\n");
    check(yaml, remove("b"), "# one\na: 1 # own\n# two\n\nc: 3\n");
    check(yaml, remove("missing"), yaml);
    check("{ a: 1, b: 2 }\n", remove("a"), "{ b: 2 }\n");
    check("{ a: 1, b: 2 }\n", remove("b"), "{ a: 1 }\n");
    check("# kept\na: 1\n", remove("a"), "# kept\n");
}

#[test]
fn renames_a_key_in_place() {
    check("a: 1 # x\nb: 2\n", rename("a", "c d"), "c d: 1 # x\nb: 2\n");
    check("'a' : 1\n", rename("a", "c"), "'c' : 1\n");
    check(
        "a:\n  - 1\n",
        rename("a", "yes: no"),
        "\"yes: no\":\n  - 1\n",
    );
    let source = "---\na: 1\nb: 2\n---\n";
    assert_eq!(
        patch_frontmatter(source, &[rename("a", "b")]),
        Err(PatchError::PropertyExists("b".to_owned()))
    );
    assert_eq!(
        patch_frontmatter(source, &[rename("x", "y")]),
        Err(PatchError::MissingProperty("x".to_owned()))
    );
}

#[test]
fn creates_and_removes_the_block() {
    assert_eq!(
        changed("Body", &[set("a", text("x"))]),
        "---\na: x\n---\nBody"
    );
    assert_eq!(
        changed("B\r\n", &[set("a", text("x"))]),
        "---\r\na: x\r\n---\r\nB\r\n"
    );
    assert_eq!(changed("---\na: 1\n---\nBody", &[remove("a")]), "Body");
    assert_eq!(changed("---\na: 1\n---", &[remove("a")]), "");
    assert_eq!(create_frontmatter("Body").apply("Body"), "---\n---\nBody");
    assert!(create_frontmatter("---\na: 1\n---\n").is_empty());
    let broken = "---\na: [\n---\nBody";
    assert_eq!(remove_frontmatter(broken).apply(broken), "Body");
    assert!(remove_frontmatter("Body").is_empty());

    let next_block = "---\na: 1\n---\n---\nnot: properties\n---\n";
    assert_eq!(
        changed(next_block, &[remove("a")]),
        "---\n---\n---\nnot: properties\n---\n"
    );
}

#[test]
fn a_list_without_indentation_can_start_with_a_link() {
    let source = "---\r\ntitle:  'It''s' # kept\r\nlinks:\r\n- [[One]]\r\n- [[Two]]  # too\r\n---\r\n\r\nBody [[One]]\t\r\n";
    assert_eq!(
        changed(source, &[set("done", Value::Bool(true))]),
        source.replace("# too\r\n", "# too\r\ndone: true\r\n")
    );
    assert_eq!(
        changed(source, &[remove("links")]),
        "---\r\ntitle:  'It''s' # kept\r\n---\r\n\r\nBody [[One]]\t\r\n"
    );
    assert_eq!(
        changed(
            "---\nrows:\n- {a: 1}\nlast: x\n---\n",
            &[set("rows", text("none")), set("last", text("y"))]
        ),
        "---\nrows: none\nlast: y\n---\n"
    );
}

#[test]
fn refuses_what_would_change_other_properties() {
    let shared = "---\na: &x one\nb: *x\n---\n";
    let entangled = |key: &str| Err(PatchError::Entangled(key.to_owned()));
    assert_eq!(
        patch_frontmatter(shared, &[set("a", text("two"))]),
        entangled("a")
    );
    assert_eq!(patch_frontmatter(shared, &[remove("a")]), entangled("a"));
    assert_eq!(
        patch_frontmatter(shared, &[move_to("b", 0)]),
        entangled("b")
    );
    assert_eq!(
        changed(shared, &[set("b", text("two"))]),
        "---\na: &x one\nb: two\n---\n"
    );
    assert!(matches!(
        patch_frontmatter("---\na: [\n---\n", &[set("b", text("x"))]),
        Err(PatchError::Unreadable(_))
    ));
}

const TEXT_PIECES: &[&str] = &[
    "a", "word", " ", "  ", "\n", "\n\n", "\t", ":", ": ", "#", " #", "-", "- ", "?", "'", "\"",
    "\\", "[", "]", "{", "}", ",", "&", "*", "!", "|", ">", "%", "@", "`", "~", "=", "<<", "---",
    "...", "null", "true", "12", "0x1f", "1e3", ".5", "é", "日本", "🎉", "\u{a0}", "\u{85}",
    "\u{2028}", "\u{feff}", "\r", "\r\n", "\0", "\u{7f}", "[[Note]]",
];

fn any_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        20 => prop::sample::select(TEXT_PIECES).prop_map(str::to_owned),
        1 => any::<char>().prop_map(String::from),
    ];
    prop::collection::vec(piece, 0..6).prop_map(|pieces| pieces.concat())
}

fn any_value() -> impl Strategy<Value = Value> {
    let scalar = prop_oneof![
        1 => Just(Value::Null),
        1 => any::<bool>().prop_map(Value::Bool),
        1 => any::<i64>().prop_map(Value::Integer),
        1 => any::<f64>().prop_map(Value::Float),
        6 => any_text().prop_map(Value::String),
    ];
    scalar.prop_recursive(4, 24, 5, |inner| {
        let entries = prop::collection::btree_map(any_text(), inner.clone(), 0..4);
        prop_oneof![
            prop::collection::vec(inner, 0..4).prop_map(Value::List),
            entries.prop_map(|entries| Value::Map(entries.into_iter().collect())),
        ]
    })
}

/// Properties in the spellings that people and other apps write.
const ENTRIES: &[&str] = &[
    "KEY: plain # note\n",
    "KEY: plain text\n  on two lines\n",
    "KEY: 'single' # note\n",
    "KEY:   \"double \\\" #\"\n",
    "KEY:\n",
    "KEY: # note\n",
    "KEY: ~\n",
    "KEY: |\n  literal\n\n  text\n",
    "KEY: |+ # note\n  kept\n\n\n",
    "KEY: >-\n  folded\n  text\n\n",
    "KEY: [a, 'b', { c: d }] # note\n",
    "KEY: [\n  a, # note\n  b\n]\n",
    "KEY: { a: 1, b: [2] }\n",
    "KEY:\n  - a # note\n  # between\n  - 'b'\n",
    "KEY:\n- a\n-\n- - 1\n  - 2\n",
    "KEY:\n  - id: x\n    nested:\n      deep: 1 # note\n  - id: y\n",
    "KEY:\n  a: 1\n  # between\n  b:\n    - 2\n",
    "KEY: !!str 5\n",
    "KEY: &KEY-anchor 1.50\n",
    "\"KEY\" : 0x1F\n",
    "# about KEY\nKEY: 2026-10-11\n",
    "\nKEY: true\n",
    "\n# apart\n\nKEY: 12:30\n",
];

fn any_entries() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(prop::sample::select(ENTRIES), 1..6).prop_map(|entries| {
        entries
            .iter()
            .enumerate()
            .map(|(index, entry)| entry.replace("KEY", &format!("k{index}")))
            .collect()
    })
}

fn values(source: &str) -> Vec<(String, Value)> {
    let frontmatter = Frontmatter::read(source).expect("frontmatter");
    let properties = frontmatter.properties().expect("valid YAML");
    properties
        .iter()
        .map(|property| (property.key.clone(), property.value.clone()))
        .collect()
}

/// Reads a value back the way it compares after a write: maps by key, and numbers by value.
fn meaning(value: &Value) -> Value {
    match value {
        Value::Integer(number) => Value::String(format!("number {}", *number as f64)),
        Value::Float(number) => Value::String(format!("number {number}").replace("-0", "0")),
        Value::List(items) => Value::List(items.iter().map(meaning).collect()),
        Value::Map(entries) => {
            let mut entries: Vec<_> = entries
                .iter()
                .map(|(key, value)| (key.clone(), meaning(value)))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Map(entries)
        }
        value => value.clone(),
    }
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(16)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases()))]

    #[test]
    fn a_patch_touches_only_its_property(
        entries in any_entries(),
        at in any::<prop::sample::Index>(),
        value in any_value(),
        windows in any::<bool>(),
        removes in any::<bool>(),
    ) {
        let line_ending = |text: String| if windows { text.replace('\n', "\r\n") } else { text };
        let at = at.index(entries.len());
        let key = format!("k{at}");
        let source = line_ending(format!("---\n{}---\nBody\n", entries.concat()));
        let before = line_ending(format!("---\n{}", entries[..at].concat()));
        let after = line_ending(format!("{}---\nBody\n", entries[at + 1..].concat()));
        let mut expected = values(&source);
        let change = if removes {
            expected.remove(at);
            remove(&key)
        } else {
            expected[at].1 = value.clone();
            set(&key, value)
        };
        let result = changed(&source, &[change]);
        if entries.len() > 1 || !removes {
            prop_assert!(result.starts_with(&before), "{result:?} lost {before:?}");
            prop_assert!(result.ends_with(&after), "{result:?} lost {after:?}");
            let meanings = |values: Vec<(String, Value)>| {
                values.into_iter().map(|(key, value)| (key, meaning(&value))).collect::<Vec<_>>()
            };
            prop_assert_eq!(meanings(values(&result)), meanings(expected));
        }
    }

    #[test]
    fn a_written_value_reads_back(first in any_value(), second in any_value(), key in any_text()) {
        let written = changed("Body", &[set(&key, first.clone())]);
        prop_assert_eq!(meaning(&values(&written)[0].1), meaning(&first));
        let rewritten = changed(&written, &[set(&key, second.clone())]);
        prop_assert_eq!(meaning(&values(&rewritten)[0].1), meaning(&second));
        prop_assert!(rewritten.ends_with("\n---\nBody"));
    }

    #[test]
    fn moves_keep_every_line(
        entries in any_entries(),
        from in any::<prop::sample::Index>(),
        to in any::<prop::sample::Index>(),
    ) {
        let source = format!("---\n{}---\n", entries.concat());
        let (from, to) = (from.index(entries.len()), to.index(entries.len()));
        let result = changed(&source, &[move_to(&format!("k{from}"), to)]);
        let mut expected = values(&source);
        let moved = expected.remove(from);
        expected.insert(to, moved);
        prop_assert_eq!(format!("{:?}", values(&result)), format!("{expected:?}"));
        let sorted = |text: &str| {
            let mut lines: Vec<_> = text.lines().map(str::to_owned).collect();
            lines.sort();
            lines
        };
        prop_assert_eq!(sorted(&result), sorted(&source));
    }

    #[test]
    fn hostile_yaml_never_panics(
        yaml in prop::collection::vec(
            prop_oneof![
                prop::sample::select(TEXT_PIECES).prop_map(str::to_owned),
                prop::sample::select(ENTRIES).prop_map(str::to_owned),
                Just("KEY: ".to_owned()),
                Just("*KEY-anchor".to_owned()),
                Just("? ".to_owned()),
                Just("\n  ".to_owned()),
            ],
            0..12,
        ),
        value in any_value(),
        index in 0..4_usize,
    ) {
        let source = format!("---\n{}\n---\nBody", yaml.concat());
        for change in [
            set("KEY", value.clone()),
            set("other", value),
            remove("KEY"),
            rename("KEY", "a: b"),
            move_to("KEY", index),
        ] {
            if let Ok(patch) = patch_frontmatter(&source, &[change]) {
                let result = patch.apply(&source);
                prop_assert!(result.ends_with("Body"));
                if let Some(frontmatter) = Frontmatter::read(&result) {
                    prop_assert!(frontmatter.properties().is_ok());
                }
            }
        }
    }
}
