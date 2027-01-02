#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{fs, sync::Arc};

use import::{Import, Progress, Record, Target};
use logseq::{Finding, Source, SourceError, import};
use notes_index::Index;
use pretty_assertions::assert_eq;
use tempfile::TempDir;
use vault::{Vault, VaultPath};

struct Place {
    graph: TempDir,
    folder: TempDir,
    vault: Vault,
}

impl Place {
    fn new(files: &[(&str, &str)]) -> Self {
        let graph = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let location = graph.path().join(path);
            fs::create_dir_all(location.parent().unwrap()).unwrap();
            fs::write(location, text).unwrap();
        }
        let folder = tempfile::tempdir().unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        Self {
            graph,
            folder,
            vault,
        }
    }

    fn source(&self) -> Result<Source, SourceError> {
        Source::read(self.graph.path(), self.folder.path())
    }

    fn import(&self) -> Import {
        let snapshot = self.vault.snapshot();
        let mut index = Index::open(self.vault.clone(), &snapshot).unwrap();
        while index.read_batch() {}
        let record = self.folder.path().join(".pitaya/record.jsonl");
        let target = Target {
            vault: self.vault.clone(),
            index: index.snapshot(),
            folder: VaultPath::parse("Logseq").unwrap(),
            record: Record::read(&record, "").unwrap(),
            progress: Arc::new(Progress::default()),
        };
        import(&self.source().unwrap(), &target).unwrap()
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join("Logseq").join(path)).unwrap()
    }
}

const ID: &str = "64a1b2c3-1111-4222-8333-444455556666";
const LOST: &str = "64a1b2c3-0000-4222-8333-444455556666";

#[test]
fn a_graph_comes_with_what_its_pages_mean() {
    let home = format!(
        "title:: Home\ntags:: [[big plan]], work\nalias:: Start\nrating:: 5\nauthor:: [[Ada]]\n\n\
         - # Hello [[Plan/Next]] and [[Unknown]]\n\
         - TODO [#A] Buy milk\n  SCHEDULED: <2024-01-30 Tue>\n  DEADLINE: <2024-01-31 Wed 10:00 .+2w>\n  \
         :LOGBOOK:\n  CLOCK: [2024-01-30]\n  :END:\n\
         - DOING Work\n\t- DONE Deep\n\t  second line\n\
         - CANCELED Old\n\
         - See (({ID})) and (({LOST})), [that]((({ID}))), ^^bright^^, `((code))`\n\
         - {{{{embed (({ID}))}}}}\n\
         - {{{{query (todo now)}}}}\n\
         - {{{{video https://example.com/v}}}} #[[two words]] #one\n\
         - ![sea](../assets/sea%20blue.png){{:height 200, :width 300}} [sheet](../assets/a.pdf)\n\
         - ````js\n  ```\n  let a = \"- [[Plan/Next]]\";\n  - no bullet\n  ````\n\
         - #+BEGIN_QUOTE\n  Said [[start]]\n  #+END_QUOTE\n\
         - On [[Jan 31st, 2024]]\n"
    );
    let plan = format!(
        "- id:: {ID}\n  The first step is long\n\t- inside\n- other\n  id:: {LOST}x\n  mood:: good\n\
         - one\n  logseq.order-list-type:: number\n"
    );
    let place = Place::new(&[
        ("pages/Home.md", &home),
        ("pages/Plan___Next.md", &plan),
        ("pages/Ada.md", "-"),
        ("pages/Old.org", "* x"),
        ("journals/2024_01_31.md", "- Day one"),
        ("assets/sea blue.png", "png"),
        ("assets/a.pdf", "pdf"),
        ("assets/a.edn", "{}"),
        ("whiteboards/Board.edn", "{}"),
        ("logseq/config.edn", "{}"),
        ("logseq/bak/Home.md", "old"),
    ]);
    let source = place.source().unwrap();
    assert_eq!((source.note_count(), source.attachment_count()), (4, 3));
    let first = place.import();
    assert_eq!((first.notes, first.attachments), (4, 3));
    assert!(first.left_out.is_empty());

    let home = format!(
        "---
tags:
  - big-plan
  - work
aliases:
  - Start
rating: 5
author: \"[[Ada]]\"
---
- # Hello [[Next|Plan/Next]] and [[Unknown]]
- [ ] [A] Buy milk (scheduled 2024-01-30) 📅 2024-01-31 10:00 🔁 every 2 weeks when done
- [ ] Work
\t- [x] Deep
\t  second line
- [x] ~~Old~~
- See [[Next#^{ID}|The first step is long]] and (({LOST})), [[Next#^{ID}|that]], ==bright==, `((code))`
- ![[Next#^{ID}]]
- `{{{{query (todo now)}}}}`
- https://example.com/v #two-words #one
- ![[sea blue.png|300]] [[a.pdf|sheet]]
- ````js
  ```
  let a = \"- [[Plan/Next]]\";
  - no bullet
  ````
- > Said [[Home|start]]
- On [[2024-01-31|Jan 31st, 2024]]"
    );
    assert_eq!(place.read("Home.md"), home);
    let plan = format!(
        "- The first step is long ^{ID}\n\t- inside\n- other\n  mood:: good\n\
         1. one"
    );
    assert_eq!(place.read("Plan/Next.md"), plan);
    assert_eq!(
        place.read("journals/2024-01-31.md"),
        "---\naliases:\n  - Jan 31st, 2024\n---\n- Day one"
    );

    let mut findings: Vec<_> = first.findings.iter().map(|(text, ..)| text).collect();
    findings.sort_unstable();
    let mut expected = [
        Finding::LostBlock,
        Finding::Macro,
        Finding::BlockProperty,
        Finding::TaskState,
        Finding::Scheduled,
        Finding::TimeLog,
        Finding::Tag,
        Finding::Org,
        Finding::Whiteboard,
    ]
    .map(Finding::text);
    expected.sort_unstable();
    assert_eq!(findings, expected);
    let again = place.import();
    assert_eq!((again.notes, again.attachments, again.here), (0, 0, 7));
}

#[test]
fn names_stay_in_the_folder_and_another_folder_is_refused() {
    let marks = "[[".repeat(1 << 16);
    let place = Place::new(&[
        ("pages/Marks.md", &marks),
        ("pages/a%2F..%2F..%2F..%2Fout.md", "- a"),
        (
            "pages/x.md",
            "title:: ../../../.pitaya/app\n\n- [a](../../../etc/passwd)",
        ),
    ]);
    let import = place.import();
    assert_eq!(import.notes, 3);
    let names = place.vault.snapshot();
    let names: Vec<_> = names
        .entries()
        .map(|entry| entry.path().to_string())
        .collect();
    assert!(
        names.iter().all(|name| name.starts_with("Logseq")),
        "{names:?}"
    );
    assert!(place.folder.path().join("Logseq").is_dir());

    let other = Place::new(&[("notes/a.md", "a")]);
    assert!(matches!(other.source(), Err(SourceError::NoPages)));
}
