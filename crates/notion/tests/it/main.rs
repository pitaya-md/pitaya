#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    io::{Cursor, Write},
};

use import::{ImportError, LeftOutReason, Progress};
use notes_index::{Index, Snapshot};
use notion::{Finding, Import, Source, SourceError, import};
use pretty_assertions::assert_eq;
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
            folder,
            vault,
            index,
        }
    }

    fn import(&self, source: &Source, progress: &Progress) -> Result<Import, ImportError> {
        let folder = VaultPath::parse("Notion").unwrap();
        import(source, &self.vault, &self.index, &folder, progress)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }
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
    let import = target.import(&source, &Progress::default()).unwrap();
    assert_eq!((import.notes, import.attachments), (3, 1));
    assert_eq!(import.left_out, []);
    let findings: Vec<_> = import.findings.iter().collect();
    let missing = "gone.pdf in Home.md".to_owned();
    assert_eq!(findings, [(Finding::MissingFile, 1, &[missing][..])]);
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
    let import = target.import(&source, &Progress::default()).unwrap();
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
    let import = target.import(&source, &Progress::default()).unwrap();
    let findings = import.findings.iter().map(|(finding, ..)| finding);
    let findings: Vec<_> = findings.collect();
    assert_eq!(findings, [Finding::Database, Finding::TextColor]);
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
fn another_export_says_what_it_is_and_a_stopped_import_leaves_nothing() {
    let inner = archive(&[(&format!("Plan {PLAN}.md"), b"# Plan")]);
    let markdown = read(&archive(&[("Export-1-Part-1.zip", &inner)]));
    assert!(matches!(markdown, Err(SourceError::Markdown)));
    let other = read(&archive(&[("site/index.html", b"<html></html>")]));
    assert!(matches!(other, Err(SourceError::NoPages)));
    assert!(matches!(read(b"text"), Err(SourceError::Damaged(_))));

    let name = format!("Plan {PLAN}.html");
    let source = read(&archive(&[(&name, &page("Plan", ""))])).unwrap();
    let target = Target::new(&[]);
    let progress = Progress::default();
    progress.cancel();
    let stopped = target.import(&source, &progress);
    assert!(matches!(stopped, Err(ImportError::Cancelled)));
    assert!(!target.folder.path().join("Notion").exists());
}
