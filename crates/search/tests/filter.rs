use std::{borrow::Cow, time::UNIX_EPOCH};

use pretty_assertions::assert_eq;
use proptest::prelude::*;
use search::{CancelToken, Document, Filter, FilterError, Index, Subject};

struct File {
    path: &'static str,
    body: &'static str,
    tags: &'static [&'static str],
    properties: &'static [(&'static str, &'static [&'static str])],
}

impl Subject for File {
    fn path(&self) -> &str {
        self.path
    }

    fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags.iter().copied()
    }

    fn property(&self, name: &str) -> Option<Vec<Cow<'_, str>>> {
        let (_, values) = self.properties.iter().find(|(known, _)| *known == name)?;
        Some(values.iter().map(|value| Cow::from(*value)).collect())
    }
}

const FILES: [File; 5] = [
    File {
        path: "Work/Meeting.md",
        body: "The happy cat met João",
        tags: &["work/urgent"],
        properties: &[("status", &["Draft"]), ("duration", &["4"])],
    },
    File {
        path: "Work/Plan.md",
        body: "A cat that is happy, and a planner",
        tags: &["homework"],
        properties: &[("status", &["Done"]), ("duration", &["12"])],
    },
    File {
        path: "Diary/2026-12-31.md",
        body: "personal things",
        tags: &["Work"],
        properties: &[("status", &[]), ("day", &["2026-12-31"])],
    },
    File {
        path: "Diary/Cat.md",
        body: "nothing",
        tags: &[],
        properties: &[("status", &["Not done yet"]), ("done", &["false"])],
    },
    File {
        path: "Files/cat photo.png",
        body: "",
        tags: &[],
        properties: &[],
    },
];

/// The places in `FILES` of what the filter keeps. The picture is not in the index.
fn kept(raw: &str) -> Vec<usize> {
    let mut index = Index::new();
    let notes = FILES.iter().filter(|file| file.path.ends_with(".md"));
    index.insert(notes.map(|file| Document {
        id: file.path.to_owned(),
        title: file.path.trim_end_matches(".md").to_owned(),
        path: file.path.to_owned(),
        body: file.body.to_owned(),
        tags: file.tags.iter().map(|tag| (*tag).to_owned()).collect(),
        properties: Vec::new(),
        modified: UNIX_EPOCH,
    }));
    let filter = Filter::parse(raw).expect("the filter is supported");
    let filter = filter.prepare(&index.snapshot(), &CancelToken::new());
    let filter = filter.expect("nothing cancels the filter");
    let files = FILES.iter().zip(0..);
    let kept = files.filter(|(file, _)| filter.accepts(*file));
    kept.map(|(_, place)| place).collect()
}

#[test]
fn keeps_what_the_language_says() {
    let cases: [(&str, &[usize]); 43] = [
        ("", &[0, 1, 2, 3, 4]),
        ("happy cat", &[0, 1]),
        ("\"happy cat\"", &[0]),
        ("joao", &[0]),
        ("plann", &[1]),
        ("\"plann\"", &[]),
        ("hapyp", &[]),
        ("cat", &[0, 1, 3, 4]),
        ("content:cat", &[0, 1]),
        ("cat -happy", &[3, 4]),
        ("-cat", &[2]),
        ("joao OR personal", &[0, 2]),
        ("happy joao OR personal", &[0, 2]),
        ("happy (joao OR planner)", &[0, 1]),
        ("-(happy joao)", &[1, 2, 3, 4]),
        ("file:cat", &[3, 4]),
        ("file:.png", &[4]),
        ("path:work", &[0, 1]),
        ("path:\"cat photo\"", &[4]),
        ("path:(work OR files) -file:plan", &[0, 4]),
        ("path:/Work/", &[0, 1]),
        ("/work", &[0, 1, 2]),
        ("-path:diary", &[0, 1, 4]),
        ("tag:#work", &[0, 2]),
        ("TAG:work/urgent", &[0]),
        ("-tag:work path:work", &[1]),
        ("[status]", &[0, 1, 2, 3]),
        ("-[status]", &[4]),
        ("[Status:done]", &[1, 3]),
        ("[status:\"done\"]", &[1]),
        ("[status:Draft OR \"Done\"]", &[0, 1]),
        ("[status:null]", &[2]),
        ("[status:-done]", &[0, 2]),
        ("[duration:<5]", &[0]),
        ("[duration:>=12]", &[1]),
        ("[day:>2026-12-01]", &[2]),
        ("[done:FALSE]", &[3]),
        ("happy path:", &[0, 1]),
        ("happy OR", &[0, 1]),
        ("happy (", &[0, 1]),
        ("happy ) joao", &[0]),
        ("happy [", &[0, 1]),
        ("\"happy ca", &[0]),
    ];
    for (raw, expected) in cases {
        assert_eq!(kept(raw), expected, "{raw}");
    }
}

#[test]
fn says_what_it_does_not_support() {
    for (raw, name) in [
        ("cat -task-todo:call", "task-todo:"),
        ("cat /ca[tp] x/", "/regular expression/"),
        ("[status:/dra?ft/]", "/regular expression/"),
    ] {
        let error = Filter::parse(raw);
        assert_eq!(error, Err(FilterError::Unsupported(name)), "{raw}");
    }
}

proptest! {
    #[test]
    fn reads_any_text_to_its_end(raw in r#"([-()\[\]:"\\<>= ]|OR|tag:|path:|é|a){0,40}"#) {
        Filter::parse(&raw).expect("no unsupported operator is in the text");
    }
}

#[test]
fn deep_groups_do_not_fill_the_stack() {
    for part in ["(", "path:", "-(", "[a:("] {
        Filter::parse(&part.repeat(100_000)).expect("the filter is supported");
    }
    Filter::parse(&format!("[a:{}", "(".repeat(100_000))).expect("the filter is supported");
}
