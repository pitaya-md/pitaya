#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod account;

use std::{
    fs,
    io::{Cursor, Write},
    path::PathBuf,
    sync::Arc,
};

use import::{Added, Fitted, Import, ImportError, LeftOutReason, Progress, Record, fit};
use notes_index::{Index, Snapshot};
use notion::{Finding, Source, SourceError, import};
use pretty_assertions::assert_eq;
use properties::{
    BuiltInType, Factory, Label, NewProperty, PropertyDefinition, PropertyTypes, VaultSchema,
};
use tempfile::TempDir;
use vault::{Vault, VaultPath};
use zip::{ZipWriter, write::SimpleFileOptions};

const HOME: &str = "15900000000000000000000000000001";
const PLAN: &str = "15900000000000000000000000000002";
const OTHER: &str = "15900000000000000000000000000003";

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        writer
            .start_file(*path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn page(title: &str, body: &str) -> Vec<u8> {
    format!(
        "<html><head><title>{title}</title><style>p {{}}</style></head><body>\
         <article class=\"page sans\"><header><h1 class=\"page-title\">{title}</h1></header>\
         <div class=\"page-body\">{body}</div></article></body></html>"
    )
    .into_bytes()
}

fn read(bytes: &[u8]) -> Result<Source, SourceError> {
    let folder = tempfile::tempdir().unwrap();
    let location = folder.path().join("Export.zip");
    fs::write(&location, bytes).unwrap();
    Source::read(&location)
}

struct Target {
    folder: TempDir,
    vault: Vault,
    index: Snapshot,
    /// It goes with the folder.
    record: PathBuf,
}

impl Target {
    fn new(notes: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for note in notes {
            fs::write(folder.path().join(note), "").unwrap();
        }
        let (vault, _) = Vault::open(folder.path()).unwrap();
        let mut index = Index::open(vault.clone(), &vault.snapshot()).unwrap();
        while index.read_batch() {}
        let index = index.snapshot();
        Self {
            record: folder.path().join(".pitaya/record.jsonl"),
            folder,
            vault,
            index,
        }
    }

    fn import(&self, source: &Source) -> Import {
        let (fitted, _) = fitted(source, &mut VaultSchema::default());
        import(source, &fitted, &self.as_target()).unwrap()
    }

    fn as_target(&self) -> import::Target {
        import::Target {
            vault: self.vault.clone(),
            index: self.index.clone(),
            folder: VaultPath::parse("Notion").unwrap(),
            record: Record::read(&self.record, "").unwrap(),
            progress: Arc::new(Progress::default()),
        }
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }
}

fn found(import: &Import) -> Vec<(&'static str, usize)> {
    let findings = import.findings.iter();
    findings
        .map(|(text, count, _)| (text.as_str(), count))
        .collect()
}

fn texts(findings: &[(Finding, usize)]) -> Vec<(&'static str, usize)> {
    let texts = findings
        .iter()
        .map(|(finding, count)| (finding.text().as_str(), *count));
    let mut texts: Vec<_> = texts.collect();
    texts.sort_unstable();
    texts
}

fn with_factory<T>(run: impl FnOnce(&mut Factory<'_>) -> T) -> T {
    let mut next = 0_u128;
    run(&mut Factory {
        new_id: &mut || {
            next += 1;
            uuid::Uuid::from_u128(next)
        },
        now: properties::Timestamp::parse("2027-01-01T00:00:00.000Z").unwrap(),
    })
}

fn fitted(source: &Source, schema: &mut VaultSchema) -> (Vec<Vec<Fitted>>, Added) {
    let types = PropertyTypes::default();
    with_factory(|factory| fit(&source.tables(), schema, &types, factory)).unwrap()
}

/// A page with properties, each as its type, its name and its value in HTML.
fn row(title: &str, properties: &[(&str, &str, &str)]) -> Vec<u8> {
    let rows: String = properties
        .iter()
        .map(|(kind, name, value)| {
            format!(
                "<tr class=\"property-row property-row-{kind}\"><th><span class=\"icon property-icon\">\
                 <svg></svg></span>{name}</th><td>{value}</td></tr>"
            )
        })
        .collect();
    format!(
        "<html><head><title>{title}</title></head><body><article class=\"page sans\"><header>\
         <h1 class=\"page-title\">{title}</h1><table class=\"properties\"><tbody>{rows}</tbody></table>\
         </header><div class=\"page-body\"><p>About {title}</p></div></article></body></html>"
    )
    .into_bytes()
}

fn table(title: &str, headers: &[&str], rows: &[&str]) -> String {
    let headers: String = headers
        .iter()
        .map(|name| format!("<th>{name}</th>"))
        .collect();
    let rows: String = rows
        .iter()
        .map(|link| {
            format!("<tr><td class=\"cell-title\"><a href=\"{link}\">x</a></td><td>y</td></tr>")
        })
        .collect();
    let title = match title {
        "" => String::new(),
        title => format!("<h4 class=\"collection-title\">{title}</h4>"),
    };
    format!(
        "{title}<table class=\"collection-content\"><thead><tr>{headers}</tr></thead>\
         <tbody>{rows}</tbody></table>"
    )
}

#[test]
fn pages_become_notes_with_their_files_and_links() {
    let home = page(
        "Home",
        &format!(
            "<p>See <a href=\"Home%20{HOME}/Plan%20{PLAN}.html\">Plan: now?</a> and \
             <a href=\"https://www.notion.so/me/Other-{OTHER}?pvs=4\">that one</a>.</p>\
             <figure class=\"image\"><a href=\"Home%20{HOME}/%25C3%25A1.png\">\
             <img style=\"width:200px\" src=\"Home%20{HOME}/%25C3%25A1.png\"/></a></figure>\
             <p><a href=\"gone.pdf\">gone</a></p>"
        ),
    );
    let plan = page(
        "Plan: now?",
        &format!("<p><a href=\"../Home%20{HOME}.html\">Home</a></p>"),
    );
    let first = archive(&[
        (&format!("Export-1/Home {HOME}.html"), &home),
        (&format!("Export-1/Home {HOME}/Plan {PLAN}.html"), &plan),
        ("Export-1/index.html", b"<html></html>"),
    ]);
    let second = archive(&[
        (&format!("Export-1/Home {HOME}/%C3%A1.png"), b"picture"),
        (
            &format!("Export-1/Home {HOME}/home {OTHER}.html"),
            &page("PLAN- now", "<p>Hi</p>"),
        ),
    ]);
    let source = read(&archive(&[
        ("Export-1-Part-1.zip", &first),
        ("Export-1-Part-2.zip", &second),
    ]))
    .unwrap();
    assert_eq!((source.note_count(), source.attachment_count()), (3, 1));

    let target = Target::new(&["Home.md"]);
    let import = target.import(&source);
    assert_eq!((import.notes, import.attachments), (3, 1));
    assert_eq!(import.left_out, []);
    let findings: Vec<_> = import.findings.iter().collect();
    let missing = "gone.pdf in Home.md".to_owned();
    assert_eq!(findings, [(Finding::MissingFile.text(), 1, &[missing][..])]);
    assert_eq!(
        target.read("Notion/Home.md"),
        "See [[Plan - now|Plan: now?]] and [[PLAN- now|that one]].\n\n![[á.png|200]]\n\ngone\n"
    );
    assert_eq!(
        target.read("Notion/Home/Plan - now.md"),
        "---\naliases:\n  - \"Plan: now?\"\n---\n[[Notion/Home|Home]]\n"
    );
    assert_eq!(target.read("Notion/Home/PLAN- now.md"), "Hi\n");
    assert_eq!(target.read("Notion/Home/á.png"), "picture");
}

#[test]
fn names_that_a_disk_does_not_take_are_changed_and_nothing_leaves_the_folder() {
    let text = page("Notes", "<p>1</p>");
    let source = read(&archive(&[
        (&format!("Notes {HOME}.html"), &text),
        (&format!("NOTES {PLAN}.html"), &page("NOTES", "<p>2</p>")),
        (&format!("CON {OTHER}.html"), &page("CON", "<p>3</p>")),
        (&format!("Notes {HOME}/a.txt"), b"a"),
        (&format!("Notes {HOME}/A.txt"), b"A"),
        (&format!("NOTES {PLAN}/a.txt"), b"b"),
        ("../../evil.txt", b"evil"),
        ("/etc/evil.txt", b"evil"),
    ]))
    .unwrap();
    let target = Target::new(&[]);
    let import = target.import(&source);
    let left_out: Vec<_> = import.left_out.iter().collect();
    assert_eq!(left_out.len(), 2);
    assert!(
        left_out
            .iter()
            .all(|file| file.reason == LeftOutReason::UnsupportedName)
    );
    // The order is that of the names in the archive.
    for (path, text) in [
        ("Notion/NOTES.md", "2\n"),
        ("Notion/Notes 2.md", "1\n"),
        ("Notion/CON_.md", "---\naliases:\n  - CON\n---\n3\n"),
        ("Notion/NOTES/a.txt", "b"),
        ("Notion/Notes 2/A.txt", "A"),
        ("Notion/Notes 2/a 2.txt", "a"),
    ] {
        assert_eq!(target.read(path), text, "{path}");
    }
}

#[test]
fn blocks_keep_their_form() {
    let body = "<h1>1. <em>Plan</em></h1>\
        <p>snake_case *star* #tag $x$ [a](b)<br/>- no list</p>\
        <p>Some <strong>bold </strong><em><strong>both</strong></em>, <mark class=\"highlight-red\">red\
        </mark> and <mark class=\"highlight-teal_background\">marked</mark></p>\
        <ol start=\"1\"><li>One<ul class=\"to-do-list\"><li><div class=\"checkbox checkbox-on\"></div>\
        <span>Done</span></li></ul></li></ol><ol start=\"2\"><li>Two</li></ol>\
        <ul class=\"toggle\"><li><details><summary>More</summary><p>Hidden</p></details></li></ul>\
        <figure class=\"callout\"><div><span class=\"icon\">🍕</span></div><div><p>Eat<br/>now</p>\
        <ul><li>a</li></ul></div></figure>\
        <pre class=\"code\"><code class=\"language-Rust\">let a = \"```\";\n</code></pre>\
        <p>So <span class=\"notion-text-equation-token\"><math><annotation>x^2</annotation></math>\
        <span class=\"katex-html\">x2</span></span></p>\
        <table class=\"collection-content\"><thead><tr><th><span class=\"icon\"></span>Name</th><th>Tags\
        </th></tr></thead><tbody><tr><td>a|b</td><td><span class=\"selected-value\">x</span>\
        <span class=\"selected-value\">y</span></td></tr></tbody></table>\
        <section>Unknown <blink>block</blink></section><script>alert(1)</script>\
        <p><a href=\"javascript:alert(1)\">bad</a></p>";
    let name = format!("Page {HOME}.html");
    let source = read(&archive(&[(&name, &page("Page", body))])).unwrap();
    let target = Target::new(&[]);
    let import = target.import(&source);
    assert_eq!(
        found(&import),
        texts(&[(Finding::Database, 1), (Finding::TextColor, 1)])
    );
    let expected = "# 1. *Plan*

snake_case \\*star\\* \\#tag \\$x$ \\[a](b)
\\- no list

Some **bold *both***, red and ==marked==

1. One
   - [x] Done
2. Two

- More

  Hidden

> [!note] 🍕 Eat
> now
>
> - a

````rust
let a = \"```\";
````

So $x^2$

| Name | Tags |
| --- | --- |
| a\\|b | x, y |

Unknown block

bad
";
    assert_eq!(target.read("Notion/Page.md"), expected);
}

#[test]
fn another_archive_is_refused_and_the_same_one_does_not_come_twice() {
    let other = read(&archive(&[("site/index.html", b"<html></html>")]));
    assert!(matches!(other, Err(SourceError::NoPages)));
    assert!(matches!(read(b"text"), Err(SourceError::Damaged(_))));

    let plan = page("Plan", "<img src=\"Plan/a.png\"/>");
    let export = |name: &str, more: &[(&str, &[u8])]| {
        let (note, file) = (format!("{name} {PLAN}.html"), format!("{name}/a.png"));
        let files: [(&str, &[u8]); 2] = [(&note, &plan), (&file, b"picture")];
        read(&archive(&[&files, more].concat())).unwrap()
    };
    let target = Target::new(&[]);
    let first = target.as_target();
    first.progress.cancel();
    let stopped = import(&export("Plan", &[]), &[], &first).unwrap();
    assert!(matches!(stopped.stopped, Some(ImportError::Cancelled)));
    assert!(!target.folder.path().join("Notion").exists());

    assert_eq!(target.import(&export("Plan", &[])).notes, 1);
    let home = (format!("Home {HOME}.html"), page("Home", ""));
    let again = target.import(&export("Renamed", &[(&home.0, &home.1)]));
    assert_eq!((again.here, again.notes, again.attachments), (2, 1, 0));
}

#[test]
fn a_database_is_a_folder_of_notes_with_typed_properties() {
    const ROWS: [&str; 3] = [
        "15900000000000000000000000000011",
        "15900000000000000000000000000012",
        "15900000000000000000000000000013",
    ];
    let status = |color: &str, name: &str| {
        format!(
            "<span class=\"status-value select-value-color-{color}\"><div class=\"status-dot\"></div>{name}</span>"
        )
    };
    let tags = "<span class=\"selected-value select-value-color-pink\">home office</span>\
                <span class=\"selected-value select-value-color-orange\">coffee</span>";
    let project = format!(
        "<a href=\"../Home%20{HOME}/Projects%20{PLAN}/House%20{}.html\">House</a>",
        ROWS[2]
    );
    let first = row(
        "Buy: paint",
        &[
            ("status", "Status", &status("green", "Done")),
            ("multi_select", "Tags", tags),
            ("number", "Price", "R$1,234.50"),
            ("number", "Size", "1.234,5"),
            ("date", "Due", "<time>@March 1, 2024 3:00 PM</time>"),
            ("date", "Seen", "<time>03/04/2024</time>"),
            (
                "checkbox",
                "Paid",
                "<div class=\"checkbox checkbox-on\"></div>",
            ),
            (
                "person",
                "Owner",
                "<span class=\"user\"><img class=\"icon user-icon\" src=\"https://x/y.png\"/>Ana</span>",
            ),
            ("file", "Files", "<a href=\"a.pdf\">a.pdf</a>"),
            ("relation", "Project", &project),
            (
                "formula",
                "Late",
                "<div class=\"checkbox checkbox-off\"></div>",
            ),
            ("rollup", "Total", "12"),
            ("created_time", "Created", "<time>@March 1, 2024</time>"),
            ("sparkle", "Odd", "?"),
            (
                "text",
                "Note",
                "See <a href=\"https://x.y/z\">this</a> | that",
            ),
        ],
    );
    let second = row(
        "Sell",
        &[
            ("status", "Status", &status("red", "Open")),
            ("multi_select", "Tags", ""),
            ("number", "Price", ""),
            ("date", "Due", "<time>@April 2, 2024</time>"),
            (
                "checkbox",
                "Paid",
                "<div class=\"checkbox checkbox-off\"></div>",
            ),
            ("relation", "Project", ""),
        ],
    );
    let names = [
        format!("Tasks%20{OTHER}/Buy%20paint%20{}.html", ROWS[0]),
        format!("Tasks%20{OTHER}/Sell%20{}.html", ROWS[1]),
    ];
    let tasks = table("", &["Name", "Status", "Due"], &[&names[1], &names[0]]);
    let linked = table("My tasks", &["Name"], &[&names[0]]);
    let projects = format!("Home%20{HOME}/Projects%20{PLAN}/House%20{}.html", ROWS[2]);
    let projects = table("Projects", &["Name", "Status"], &[&projects]);
    let gone = table("Gone", &["Name"], &[&names[0], "nowhere.html"]);
    let house = row(
        "House",
        &[("text", "Status", "fine"), ("email", "Mail", "a@b.co")],
    );
    let source = read(&archive(&[
        (
            &format!("Home {HOME}.html"),
            &page("Home", &format!("{projects}{linked}{gone}")),
        ),
        (
            &format!("Home {HOME}/Projects {PLAN}/House {}.html", ROWS[2]),
            &house,
        ),
        (&format!("Tasks {OTHER}.html"), &page("Tasks", &tasks)),
        (&format!("Tasks {OTHER}/a.pdf"), b"pdf"),
        (&format!("Tasks {OTHER}/Buy paint {}.html", ROWS[0]), &first),
        (&format!("Tasks {OTHER}/Sell {}.html", ROWS[1]), &second),
    ]))
    .unwrap();

    let types = PropertyTypes::default();
    let mut schema = VaultSchema::default();
    with_factory(|factory| {
        let mut add = |name: &str, kind: BuiltInType| {
            let property = NewProperty {
                name: Label::parse(name).unwrap(),
                kind: kind.into(),
                key: None,
            };
            let property = PropertyDefinition::new(property, &schema, &types, factory);
            schema.add(property, &types).unwrap();
        };
        add("Paid", BuiltInType::Number);
        add("Due", BuiltInType::Date);
    });
    let before = schema.clone();
    let mut next = 100_u128;
    let (fitted, added) = fit(
        &source.tables(),
        &mut schema,
        &types,
        &mut Factory {
            new_id: &mut || {
                next += 1;
                uuid::Uuid::from_u128(next)
            },
            now: properties::Timestamp::parse("2027-01-01T00:00:00.000Z").unwrap(),
        },
    )
    .unwrap();
    for definition in before.properties() {
        assert_eq!(schema.by_id(&definition.id), Some(definition));
    }

    let target = Target::new(&[]);
    let into = target.as_target();
    let import = import(&source, &fitted, &into).unwrap();
    assert_eq!((import.notes, import.databases), (6, 2));
    let expected = [
        (Finding::Database, 1),
        (Finding::Relation, 1),
        (Finding::Computed, 2),
        (Finding::Unit, 1),
        (Finding::WholeDate, 1),
        (Finding::UnreadColumn, 2),
        (Finding::UnknownProperty, 1),
        (Finding::MissingFile, 1),
    ];
    assert_eq!(found(&import), texts(&expected));

    // The table that shows a row without a page stays.
    assert_eq!(
        target.read("Notion/Home.md"),
        "[[Projects]]\n\n[[Tasks|My tasks]]\n\n#### Gone\n\n\
         | Name |  |\n| --- | --- |\n| [[Buy - paint\\|x]] | y |\n| x | y |\n"
    );
    assert_eq!(
        target.read("Notion/Tasks/Tasks.md"),
        "---\ndatabase:\n  version: 1\n  views:\n    - id: table\n      type: table\n      name: Table\n\
         \x20     columns:\n        - status-tasks\n        - due\n        - due-notion\n\
         \x20     order:\n        - Sell\n        - Buy - paint\n---\n"
    );
    let option = |key: &str, label: &str| {
        let options = schema.get(key).unwrap().options();
        let option = options.iter().find(|option| option.label.as_str() == label);
        option.unwrap().id.to_string()
    };
    let note = format!(
        "---
aliases:
  - \"Buy: paint\"
status-tasks: {}
due: 2024-03-01
due-notion: March 1, 2024 3:00 PM
tags-2:
  - {}
  - {}
price: 1234.5
size: 1.234,5
seen: 03/04/2024
paid-tasks: true
owner:
  - Ana
Files:
  - \"[[a.pdf]]\"
Project:
  - \"[[House]]\"
late: \"false\"
total: \"12\"
created: 2024-03-01
odd: \"?\"
note: See this (https://x.y/z) | that
---
About Buy: paint
",
        option("status-tasks", "Done"),
        option("tags-2", "home office"),
        option("tags-2", "coffee"),
    );
    assert_eq!(target.read("Notion/Tasks/Buy - paint.md"), note);
    assert_eq!(
        target.read("Notion/Home/Projects/House.md"),
        "---\nstatus: fine\nmail: a@b.co\n---\nAbout House\n"
    );
    let report = target.read("Notion/Notion import.md");
    for line in [
        "| Project | Relation | Project | Links | Links to the notes of [[Projects]] |",
        "| Total | Rollup | Total | Text | The value that it had in Notion, not calculated again |",
        "| Paid | Checkbox | Paid (Tasks) | Checkbox |  |",
    ] {
        assert!(report.contains(line), "{report}");
    }

    let mut undone = schema.clone();
    added.remove(&mut undone, &types).unwrap();
    assert_eq!(undone, before);
}

#[test]
fn an_export_in_markdown_has_only_the_types_that_every_value_shows() {
    const ROWS: [&str; 4] = [
        "15900000000000000000000000000011",
        "15900000000000000000000000000012",
        "15900000000000000000000000000013",
        "15900000000000000000000000000014",
    ];
    let tasks = format!("Home {HOME}/Tasks {OTHER}");
    let tasks_link = format!("Home%20{HOME}/Tasks%20{OTHER}");
    let home = format!(
        "# Home\n\n<aside>\n💡 Mind **this**\n\n- [Plan: now?](Home%20{HOME}/Plan%20{PLAN}.md)\n\n</aside>\n\n\
         [Tasks]({tasks_link}.csv)\n\n![a.png](Home%20{HOME}/a%20b.png)\n\n\
         ```\n<aside>\n[x]({tasks_link}.csv)\n```\n\n\
         [Gone](Home%20{HOME}/Gone%20{}.csv) and [web](https://x.y/z)\n",
        ROWS[3]
    );
    let all = "\u{feff}Name,Paid,Price,Due,Status,Plan,Note\r\n\
               Sell,No,,\"April 2, 2024\",Open,,\r\n\
               Buy: paint,Yes,\"R$1,234.50\",\"March 1, 2024 3:00 PM\",Done,Plan: now? (x.md),\"one\r\n\r\nPaid: two\"\r\n\
               Lost,No,,,Open,,\r\n";
    let shown = "\u{feff}Name,Status,Due\r\nSell,Open,\r\n";
    let buy = format!(
        "# Buy: paint\n\nPaid: Yes\nPrice: R$1,234.50\nDue: March 1, 2024 3:00 PM\nStatus: Done\n\
         Plan: Plan: now? (../Plan%20{PLAN}.md)\nNote: one\n\nPaid: two\n\nStatus: of the wall\n"
    );
    let sell = "# Sell\n\nPaid: No\nDue: April 2, 2024\nStatus: Open";
    let inner = archive(&[
        (&format!("Export-1/Home {HOME}.md"), home.as_bytes()),
        (&format!("Export-1/Home {HOME}/a b.png"), b"png"),
        (
            &format!("Export-1/Home {HOME}/Plan {PLAN}.md"),
            b"# Plan: now?\n\nDue: soon\n",
        ),
        (&format!("Export-1/{tasks}.csv"), shown.as_bytes()),
        (&format!("Export-1/{tasks}_all.csv"), all.as_bytes()),
        (
            &format!("Export-1/{tasks}/Buy paint {}.md", ROWS[0]),
            buy.as_bytes(),
        ),
        (
            &format!("Export-1/{tasks}/Sell {}.md", ROWS[1]),
            sell.as_bytes(),
        ),
    ]);
    let source = read(&archive(&[("Export-1-Part-1.zip", &inner)])).unwrap();
    assert!(!source.has_types());
    let target = Target::new(&[]);
    let import = target.import(&source);
    assert_eq!(
        (import.notes, import.attachments, import.databases),
        (5, 2, 1)
    );
    let expected = [
        (Finding::RowsWithoutPage, 1),
        (Finding::Relation, 1),
        (Finding::Unit, 1),
        (Finding::WholeDate, 1),
        (Finding::MissingFile, 1),
    ];
    assert_eq!(found(&import), texts(&expected));

    assert_eq!(
        target.read("Notion/Home.md"),
        format!(
            "> [!tip] Mind **this**\n> - [[Plan - now|Plan: now?]]\n\n[[Tasks]]\n\n![[a b.png]]\n\n\
             ```\n<aside>\n[x]({tasks_link}.csv)\n```\n\nGone and [web](https://x.y/z)\n"
        )
    );
    assert_eq!(
        target.read("Notion/Home/Plan - now.md"),
        "---\naliases:\n  - \"Plan: now?\"\n---\nDue: soon\n"
    );
    assert_eq!(
        target.read("Notion/Home/Tasks/Tasks.md"),
        "---\ndatabase:\n  version: 1\n  views:\n    - id: table\n      type: table\n      name: Table\n\
         \x20     columns:\n        - status\n        - due\n        - due-notion\n\
         \x20     order:\n        - Sell\n        - Buy - paint\n---\n"
    );
    assert_eq!(
        target.read("Notion/Home/Tasks/Buy - paint.md"),
        "---
aliases:
  - \"Buy: paint\"
status: Done
due: 2024-03-01
due-notion: March 1, 2024 3:00 PM
paid: true
price: 1234.5
Plan:
  - \"[[Plan - now|Plan: now?]]\"
note: |-
  one

  Paid: two
---
Status: of the wall
"
    );
    assert_eq!(
        target.read("Notion/Home/Tasks/Sell.md"),
        "---\nstatus: Open\ndue: 2024-04-02\npaid: false\n---\n"
    );
    // One row has no page, so the file with all of them came too.
    assert_eq!(target.read("Notion/Home/Tasks.csv"), all);
    let report = target.read("Notion/Notion import.md");
    assert!(
        report.contains("| Status | Not in the export | Status | Text |"),
        "{report}"
    );
}

#[test]
fn a_page_that_starts_with_a_divider_has_no_properties_from_its_text() {
    let deep = format!(
        "{}deep\n{}",
        "<aside>\n".repeat(5_000),
        "</aside>\n".repeat(5_000)
    );
    let formats: [(&str, [Vec<u8>; 2]); 2] = [
        (
            "html",
            ["Home", "A: b"].map(|title| page(title, "<hr/><p>mine: 1</p><hr/><p>End</p>")),
        ),
        (
            "md",
            ["Home", "A: b"]
                .map(|title| format!("# {title}\n\n---\n\nmine: 1\n\n---\n\nEnd\n").into_bytes()),
        ),
    ];
    for (extension, [home, other]) in formats {
        let source = read(&archive(&[
            (&format!("Home {HOME}.{extension}"), &home),
            (&format!("A b {PLAN}.{extension}"), &other),
            (&format!("Deep {OTHER}.md"), deep.as_bytes()),
        ]))
        .unwrap();
        let target = Target::new(&[]);
        target.import(&source);
        let text = "***\n\nmine: 1\n\n---\n\nEnd\n";
        assert_eq!(target.read("Notion/Home.md"), text);
        let titled = format!("---\naliases:\n  - \"A: b\"\n---\n{text}");
        assert_eq!(target.read("Notion/A - b.md"), titled);
    }
}
