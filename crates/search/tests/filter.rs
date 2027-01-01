use std::{
    borrow::Cow,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, UNIX_EPOCH},
};

use pretty_assertions::assert_eq;
use proptest::prelude::*;
use search::{CancelToken, Document, Filter, Index, PreparedFilter, Subject};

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

fn document(path: &str, body: &str, tags: &[&str]) -> Document {
    Document {
        id: path.to_owned(),
        title: path.trim_end_matches(".md").to_owned(),
        path: path.to_owned(),
        body: body.to_owned(),
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        properties: Vec::new(),
        modified: UNIX_EPOCH,
    }
}

/// The places in `FILES` of what the filter keeps. The picture is not in the index.
fn kept(raw: &str) -> Vec<usize> {
    let mut index = Index::new();
    let notes = FILES.iter().filter(|file| file.path.ends_with(".md"));
    index.insert(notes.map(|file| document(file.path, file.body, file.tags)));
    let filter = Filter::parse(raw).expect("the filter is supported");
    let read = |path: &str| {
        let file = FILES.iter().find(|file| file.path == path)?;
        Some(file.body.into())
    };
    let filter = filter.prepare(&index.snapshot(), &[], read, &CancelToken::new());
    let filter = filter.expect("nothing cancels the filter");
    let files = FILES.iter().zip(0..);
    let kept = files.filter(|(file, _)| filter.accepts(*file));
    kept.map(|(_, place)| place).collect()
}

#[test]
fn keeps_what_the_language_says() {
    let cases: [(&str, &[usize]); 56] = [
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
        ("match-case:cat", &[0, 1, 4]),
        ("match-case:(Cat OR João)", &[0, 3]),
        ("match-case:(joao OR ignore-case:PLAN)", &[1]),
        ("match-case:tag:Work", &[2]),
        ("match-case:[status:draft]", &[]),
        ("/CA[TP] (that|met)/", &[0, 1]),
        ("match-case:/CA[TP]/", &[]),
        ("content:/cat/", &[0, 1]),
        ("path:/^diary\\/\\d{4}-/", &[2]),
        ("/Diary/Cat", &[3]),
        ("/work/plan/", &[1]),
        ("[status:/^d(raft|one)$/]", &[0, 1]),
        ("-/a/ [status]", &[]),
    ];
    for (raw, expected) in cases {
        assert_eq!(kept(raw), expected, "{raw}");
    }
}

const NOTE: &str = "---
status: Secret
---
Opening words

# Trip to Rome
- [ ] book the train
- [x] pay the **hotel**
  for two nights
- pack a bag

> A quote on
> two lines

## Food
1. pizza
   - gelato
";

#[test]
fn looks_inside_one_part_of_the_text() {
    let mut index = Index::new();
    index.insert([document("Note.md", NOTE, &[])]);
    let has = |raw: &str| {
        let filter = Filter::parse(raw).expect("the filter is supported");
        let read = |_: &str| Some(NOTE.into());
        let filter = filter.prepare(&index.snapshot(), &[], read, &CancelToken::new());
        let filter = filter.expect("nothing cancels the filter");
        let file = File {
            path: "Note.md",
            body: NOTE,
            tags: &[],
            properties: &[],
        };
        filter.accepts(&file)
    };
    for raw in [
        "line:(train book)",
        "line:(pay -train)",
        "line:\"the hotel\"",
        "line:/^- pack/",
        "line:(nights OR missing)",
        "block:(pay nights)",
        "block:(quote lines)",
        "section:(rome bag lines)",
        "section:(opening -rome)",
        "section:task-todo:train",
        "task:book",
        "task:\"\"",
        "task-todo:train",
        "task-done:hotel",
        "task:match-case:(book -Train)",
        "/two nights\\n- pack/",
        "secret",
        "/^status: s/",
        "train line:",
        "-line:(train hotel)",
    ] {
        assert!(has(raw), "{raw}");
    }
    for raw in [
        "line:(train hotel)",
        "line:/train$\\n/",
        "block:(train hotel)",
        "block:(pizza gelato)",
        "section:(rome food)",
        "task:bag",
        "task-todo:hotel",
        "task-done:train",
        "task:match-case:Book",
        "line:secret",
        "content:/^status/",
        "line:block:quote",
    ] {
        assert!(!has(raw), "{raw}");
    }
}

#[test]
fn reads_only_the_notes_that_decide() {
    let mut index = Index::new();
    let body = "a cat and a dog";
    let paths = ["Work/One.md", "Work/Two.md", "Home/Three.md"];
    index.insert(paths.map(|path| document(path, body, &[])));
    index.insert([document("Work/Four.md", "a bird", &[])]);
    let reads = AtomicUsize::new(0);
    let prepare = |raw: &str, index: &Index, earlier: &[PreparedFilter]| {
        reads.store(0, Ordering::Relaxed);
        let filter = Filter::parse(raw).expect("the filter is supported");
        let read = |_: &str| {
            reads.fetch_add(1, Ordering::Relaxed);
            Some(body.into())
        };
        let filter = filter.prepare(&index.snapshot(), earlier, read, &CancelToken::new());
        let filter = filter.expect("nothing cancels the filter");
        (filter, reads.load(Ordering::Relaxed))
    };
    assert_eq!(prepare("cat path:work", &index, &[]).1, 0);
    assert_eq!(prepare("path:work line:(cat dog)", &index, &[]).1, 2);
    assert_eq!(prepare("file:two OR /d.g/", &index, &[]).1, 3);

    let (known, _) = prepare("line:(cat dog)", &index, &[]);
    let known = [known];
    assert_eq!(prepare("line:(cat dog)", &index, &known).1, 0);
    assert_eq!(prepare("line:(cat)", &index, &known).1, 3);
    index.remove(paths[0]);
    index.insert([Document {
        modified: UNIX_EPOCH + Duration::from_secs(1),
        ..document(paths[0], body, &[])
    }]);
    assert_eq!(prepare("line:(cat dog)", &index, &known).1, 1);
}

#[test]
fn says_what_cannot_work() {
    for (raw, message) in [
        (
            "cat line:(tag:call)",
            "“tag:” is about files, so it cannot be inside “line:”, “task:” and the like",
        ),
        (
            "cat /ca[tp x/",
            "“/ca[tp x/” does not work: unclosed character class",
        ),
        (
            "[status:/dra(ft/]",
            "“/dra(ft/” does not work: unclosed group",
        ),
    ] {
        let error = Filter::parse(raw).expect_err(raw);
        assert_eq!(error.to_string(), message);
    }
    let paths = ["/home/user/", "/home", "path:/Work/Plans/", "and /or", "//"];
    for path in paths {
        Filter::parse(path).expect("a path is no expression");
    }
}

proptest! {
    #[test]
    fn reads_any_text_to_its_end(raw in r#"([-()\[\]:"\\<>=/ ]|OR|tag:|path:|line:|match-case:|é|a){0,40}"#) {
        Filter::parse(&raw).ok();
    }
}

#[test]
fn deep_groups_do_not_fill_the_stack() {
    for part in ["(", "path:", "-(", "[a:(", "line:"] {
        Filter::parse(&part.repeat(100_000)).expect("the filter is supported");
    }
    Filter::parse(&format!("[a:{}", "(".repeat(100_000))).expect("the filter is supported");
}
