#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{fs, path::PathBuf, sync::Arc, time::SystemTime};

use base64ct::{Base64, Encoding};
use evernote::{Finding, Source, SourceError, import};
use import::{Import, Progress, Record, Target};
use md5::{Digest, Md5};
use notes_index::Index;
use pretty_assertions::assert_eq;
use tempfile::TempDir;
use vault::{Vault, VaultPath};

fn note(title: &str, created: &str, content: &str, more: &str) -> String {
    format!(
        "<note><title>{title}</title><created>{created}</created><updated>20240102T120000Z</updated>\
         {more}<content><![CDATA[<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-note SYSTEM \
         \"http://xml.evernote.com/pub/enml2.dtd\"><en-note>{content}</en-note>]]></content></note>"
    )
}

fn resource(data: &[u8], kind: &str, name: &str) -> String {
    let data = Base64::encode_string(data);
    let (start, end) = data.split_at(data.len() / 2);
    format!(
        "<resource><data encoding=\"base64\">\n{start}&#13;\n{end}\n</data><mime>{kind}</mime>\
         <resource-attributes><file-name>{name}</file-name></resource-attributes></resource>"
    )
}

fn media(data: &[u8], kind: &str) -> String {
    let hash: String = Md5::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("<en-media hash=\"{hash}\" type=\"{kind}\"/>")
}

fn export(notes: &[String]) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-export SYSTEM \
         \"http://xml.evernote.com/pub/evernote-export4.dtd\"><en-export version=\"10.0\">{}</en-export>",
        notes.concat()
    )
}

struct Place {
    folder: TempDir,
    vault: Vault,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        Self { folder, vault }
    }

    fn source(&self, files: &[(&str, &str)]) -> Result<Source, SourceError> {
        let exports = self.folder.path().join(".exports");
        fs::create_dir_all(&exports).unwrap();
        let files: Vec<PathBuf> = files
            .iter()
            .map(|(name, text)| {
                let location = exports.join(name);
                fs::write(&location, text).unwrap();
                location
            })
            .collect();
        Source::read(&files)
    }

    fn import(&self, source: &Source) -> Import {
        let snapshot = self.vault.snapshot();
        let mut index = Index::open(self.vault.clone(), &snapshot).unwrap();
        while index.read_batch() {}
        let record = self.folder.path().join(".pitaya/record.jsonl");
        let target = Target {
            vault: self.vault.clone(),
            index: index.snapshot(),
            folder: VaultPath::parse("Evernote").unwrap(),
            record: Record::read(&record, "").unwrap(),
            progress: Arc::new(Progress::default()),
        };
        import(source, &target).unwrap()
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join("Evernote").join(path)).unwrap()
    }
}

const PICTURE: &[u8] = b"a picture";
const SHEET: &[u8] = b"a sheet";

#[test]
fn notes_come_with_their_text_files_tasks_and_links() {
    let content = format!(
        "<div>First line</div><div>Second <b>line</b> &amp; <i>more</i></div><div><br/></div>\
         <div><en-todo checked=\"true\"/>Milk</div><div><en-todo/>Bread</div><div>After</div>\
         <ul><li><div>One</div></li><ul style=\"--en-todo:true;\">\
         <li style=\"--en-checked:true;\"><div>Deep</div></li></ul><li><div>Two</div></li></ul>\
         <div style=\"--en-codeblock:true;\"><div>let a;</div><div>  b</div></div>\
         <div>{}</div><table><tr><td><div>A</div></td><td>B</td></tr><tr><td>1</td><td>2</td></tr></table>\
         <div><a href=\"evernote:///view/1/s1/a/a/\">Plan: B</a> and \
         <a href=\"evernote:///view/1/s1/b/b/\">Gone</a></div>\
         <div style=\"--en-task-group:true; --en-id:g1;\"></div>\
         <en-crypt cipher=\"AES\">c2VjcmV0</en-crypt>",
        media(PICTURE, "image/png")
    );
    let task = |title: &str, weight: &str, more: &str| {
        format!(
            "<task><title>{title}</title>{more}<sortWeight>{weight}</sortWeight>\
             <taskGroupNoteLevelID>g1</taskGroupNoteLevelID><timeZone>Europe/Budapest</timeZone></task>"
        )
    };
    let more = [
        "<tag>to do</tag><tag>work</tag><note-attributes><author>Ada</author>\
         <source-url>https://example.com/a?b=1&amp;c=2</source-url></note-attributes>"
            .to_owned(),
        resource(PICTURE, "image/png", "sea.png"),
        resource(SHEET, "application/x-sheet", "../../Sheet.numbers"),
        task(
            "Later",
            "Q",
            "<taskStatus>open</taskStatus><dueDate>20220528T215959Z</dueDate>\
             <dueDateUIOption>date_only</dueDateUIOption>",
        ),
        task(
            "First",
            "C",
            "<taskStatus>completed</taskStatus><statusUpdated>20220520T221221Z</statusUpdated>",
        ),
    ];
    let place = Place::new();
    let source = place
        .source(&[
            (
                "Home.enex",
                &export(&[note("Trip", "20240101T120000Z", &content, &more.concat())]),
            ),
            (
                "Work.enex",
                &export(&[note(
                    "Plan: B",
                    "20240101T120000Z",
                    &media(PICTURE, "image/png"),
                    &resource(PICTURE, "image/png", "sea.png"),
                )]),
            ),
        ])
        .unwrap();
    assert_eq!((source.note_count(), source.attachment_count()), (2, 2));
    let first = place.import(&source);
    assert_eq!((first.notes, first.attachments), (2, 2));
    assert!(first.left_out.is_empty());

    let trip = "---
tags:
  - to-do
  - work
created: 2024-01-01
updated: 2024-01-02
source: https://example.com/a?b=1&c=2
author: Ada
---
First line
Second **line** & *more*

- [x] Milk
- [ ] Bread

After

- One
  - [x] Deep
- Two

```
let a;
  b
```

![[sea.png]]

| A | B |
| --- | --- |
| 1 | 2 |

[[Plan - B|Plan: B]] and Gone

- [x] First ✅ 2022-05-21
- [ ] Later 📅 2022-05-28

*Encrypted text, which stays in Evernote*

[[-..-Sheet.numbers|../../Sheet.numbers]]";
    assert_eq!(place.read("Home/Trip.md"), trip);
    let plan = place.read("Work/Plan - B.md");
    assert!(plan.starts_with("---\naliases:\n  - \"Plan: B\"\n") && plan.ends_with("![[sea.png]]"));
    assert_eq!(place.read("Home/Attachments/sea.png"), "a picture");
    let changed = fs::metadata(place.folder.path().join("Evernote/Home/Trip.md"));
    let noon = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_704_196_800);
    assert_eq!(changed.unwrap().modified().unwrap(), noon);

    let findings: Vec<_> = first.findings.iter().map(|(text, ..)| text).collect();
    for finding in [Finding::Encrypted, Finding::LostLink, Finding::Tag] {
        assert!(findings.contains(&finding.text()));
    }
    assert_eq!(findings.len(), 3);
    let again = place.import(&source);
    assert_eq!((again.notes, again.attachments, again.here), (0, 0, 4));
}

#[test]
fn notes_with_the_same_name_all_come_and_a_note_exported_twice_comes_once() {
    let one = note("Day", "20240101T120000Z", "<div>one</div>", "");
    let other = note("Day", "20240101T120000Z", "<div>other</div>", "");
    let place = Place::new();
    let files = [
        ("All.enex", &*export(&[one.clone(), other])),
        ("Days.enex", &*export(&[one])),
    ];
    let source = place.source(&files).unwrap();
    assert_eq!(source.note_count(), 2);
    place.import(&source);
    assert!(place.read("All/Day.md").ends_with("one"));
    assert!(place.read("All/Day 2.md").ends_with("other"));
    assert_eq!(place.import(&source).here, 2);
}

#[test]
fn a_damaged_or_hostile_file_gives_what_it_can() {
    let place = Place::new();
    let whole = note("Whole", "20240101T120000Z", "<div>text</div>", "");
    let cut = export(&[whole.clone(), whole]).replace("</note></en-export>", "");
    let source = place.source(&[("Cut.enex", &cut)]).unwrap();
    assert_eq!(source.note_count(), 1);
    assert_eq!(place.import(&source).left_out.len(), 1);

    let named = |title| note(title, "20240101T120000Z", "<div>text</div>", "");
    let broken = export(&[
        named("One"),
        named("Two").replace("</created>", ""),
        named("Three"),
    ]);
    let source = place.source(&[("Broken.enex", &broken)]).unwrap();
    assert_eq!(source.note_count(), 2);
    let came = place.import(&source);
    assert_eq!(came.left_out[0].path, "Broken: Two");
    assert!(place.read("Broken/Three.md").ends_with("text"));

    let bomb = "<!DOCTYPE x [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;\">]>";
    let deep = format!("{}x{}", "<div>".repeat(20_000), "</div>".repeat(20_000));
    let nested = format!("{}&b;{}", "<a>".repeat(20_000), "</a>".repeat(20_000));
    let hostile = [
        note("../../&b; ..", "20240101T120000Z", &deep, &nested),
        note(
            "",
            "no",
            "a < b & c",
            &resource(b"x", "image/png", "/etc/x.png"),
        ),
    ];
    let hostile = export(&hostile).replacen("<en-export", &format!("{bomb}<en-export"), 1);
    let source = place.source(&[("Hostile.enex", &hostile)]).unwrap();
    let import = place.import(&source);
    assert_eq!((import.notes, import.attachments), (2, 1));
    assert!(place.read("Hostile/-..-&b;.md").ends_with("\nx"));
    assert!(place.read("Hostile/Untitled.md").contains("a < b & c"));
    assert_eq!(place.read("Hostile/Attachments/-etc-x.png"), "x");

    let page = place.source(&[("Page.enex", "<html><body/></html>")]);
    assert!(matches!(page, Err(SourceError::NoNotes)));
}
