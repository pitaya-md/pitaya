use std::{
    env, fs,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use crate::common::{Notes, path};
use notes_index::{
    Bookmarks, FailedEditReason, Move, Moves, RenameError, RenameReport, resume_rename,
};
use pretty_assertions::assert_eq;

fn rename(notes: &mut Notes, from: &str, to: &str) -> RenameReport {
    let snapshot = notes.snapshot();
    let plan = snapshot
        .plan_rename(&notes.vault, &path(from), &path(to))
        .unwrap();
    plan.apply(&notes.vault).unwrap()
}

/// Renames `from` in a vault where `From.md` has the text, and returns its new text.
fn relinked(files: &[&str], source: &str, text: &str, from: &str, to: &str) -> String {
    let mut all: Vec<_> = files.iter().map(|file| (*file, "")).collect();
    all.push((source, text));
    let mut notes = Notes::new(&all);
    let report = rename(&mut notes, from, to);
    assert!(report.failed.is_empty(), "{report:?}");
    let source = crate::common::path(source);
    let moved = if source == path(from) {
        to
    } else {
        source.as_str()
    };
    notes.text(moved)
}

#[test]
fn keeps_the_style_of_each_link() {
    let cases = [
        ("[[Plan]]", "[[Goals]]"),
        ("![[Plan#Part|shown]]", "![[Goals#Part|shown]]"),
        ("[[Work/Plan]]", "[[Archive/Goals]]"),
        ("[[Work/Plan.md#^id]]", "[[Archive/Goals.md#^id]]"),
        ("[[/Work/Plan]]", "[[/Archive/Goals]]"),
        ("[[ plan ]]", "[[ Goals ]]"),
        ("`[[Plan]]`", "`[[Goals]]`"),
        ("| [[Plan\\|a]] |\n|---|", "| [[Goals\\|a]] |\n|---|"),
        ("[a](Work/Plan.md)", "[a](Archive/Goals.md)"),
        ("[a](./Work/Plan.md \"t\")", "[a](./Archive/Goals.md \"t\")"),
        ("[a](/Work/Plan#Part%201)", "[a](/Archive/Goals#Part%201)"),
        ("[a](<Work/Plan.md>)", "[a](<Archive/Goals.md>)"),
        ("![a](Plan.md)", "![a](Goals.md)"),
        ("[a]: Work/Plan.md 'title'", "[a]: Archive/Goals.md 'title'"),
        (
            "---\nup: \"[[Plan|a]]\" # why\nall:\n  - '[[Work/Plan]]'\n  - x\n---\n",
            "---\nup: \"[[Goals|a]]\" # why\nall:\n  - '[[Archive/Goals]]'\n  - x\n---\n",
        ),
        ("[[Missing]] [w](https://x.org/Plan.md) @[[Plan]]", ""),
    ];
    for (before, after) in cases {
        let after = if after.is_empty() { before } else { after };
        let text = relinked(
            &["Work/Plan.md"],
            "From.md",
            before,
            "Work/Plan.md",
            "Archive/Goals.md",
        );
        assert_eq!(text, after);
    }
}

#[test]
fn a_markdown_link_escapes_the_new_name() {
    let rename = |text| relinked(&["Plan.md"], "From.md", text, "Plan.md", "Ação (1) #2.md");
    assert_eq!(rename("[a](Plan.md)"), "[a](Ação%20%281%29%20%232.md)");
    assert_eq!(rename("[a](<Plan.md>)"), "[a](<Ação (1) %232.md>)");
    let back = relinked(
        &["Ação.md"],
        "From.md",
        "[a](A%C3%A7%C3%A3o.md)",
        "Ação.md",
        "Opção.md",
    );
    assert_eq!(back, "[a](Op%C3%A7%C3%A3o.md)");
}

#[test]
fn a_name_that_ends_a_wikilink_becomes_a_markdown_link() {
    let text = "[[Plan]] ![[Plan#A b|shown]]\n";
    let mut notes = Notes::new(&[
        ("Plan.md", ""),
        ("From.md", text),
        ("Has.md", "---\nup: \"[[Plan]]\"\n---\n"),
    ]);
    let report = rename(&mut notes, "Plan.md", "C# [x].md");
    assert_eq!(
        notes.text("From.md"),
        "[Plan](C%23%20[x].md) ![shown](C%23%20[x].md#A%20b)\n"
    );
    assert_eq!(report.unwritable.len(), 1);
    assert_eq!(report.unwritable[0].path, path("Has.md"));
    assert_eq!(report.unwritable[0].text, "[[Plan]]");
}

#[test]
fn a_name_grows_when_another_note_would_take_the_link() {
    let grown = relinked(
        &["Plan.md", "Work/Log.md"],
        "From.md",
        "[[Log]] [[Plan]]",
        "Work/Log.md",
        "Work/Plan.md",
    );
    assert_eq!(grown, "[[Work/Plan]] [[Plan]]");
    let taken = relinked(
        &["Work/Plan.md", "Log.md"],
        "From.md",
        "[[Log]] [[Plan]]",
        "Log.md",
        "Plan.md",
    );
    assert_eq!(taken, "[[Plan]] [[Work/Plan]]");
}

#[test]
fn a_moved_note_keeps_its_relative_links() {
    let moved = |to| {
        relinked(
            &["Work/Log.md", "img/a.png"],
            "Work/Plan.md",
            "[l](Log.md) ![i](../img/a.png) [[Log]] [me](#Part) [self](Plan.md)",
            "Work/Plan.md",
            to,
        )
    };
    assert_eq!(
        moved("Archive/old/Plan.md"),
        "[l](../../Work/Log.md) ![i](../../img/a.png) [[Log]] [me](#Part) [self](Plan.md)"
    );
    assert_eq!(
        moved("Goals.md"),
        "[l](Work/Log.md) ![i](img/a.png) [[Log]] [me](#Part) [self](Goals.md)"
    );
}

#[test]
fn a_folder_takes_its_notes_attachments_and_bookmarks_along() {
    let mut notes = Notes::new(&[
        ("Work/Plan.md", "[l](Log.md) ![[Work/pic.png]]"),
        ("Work/Log.md", ""),
        ("Work/pic.png", ""),
        ("From.md", "[[Work/Plan]] ![p](Work/pic.png)"),
        (
            ".pitaya/bookmarks.json",
            "{\"version\":1,\"items\":[{\"path\":\"Work/Plan.md\",\"addedAt\":5,\"note\":\"x\"}]}",
        ),
    ]);
    let report = rename(&mut notes, "Work", "Archive/2026");
    assert_eq!(
        report.updated,
        [path("Archive/2026/Plan.md"), path("From.md")]
    );
    assert_eq!(
        notes.text("Archive/2026/Plan.md"),
        "[l](Log.md) ![[Archive/2026/pic.png]]"
    );
    assert_eq!(
        notes.text("From.md"),
        "[[Archive/2026/Plan]] ![p](Archive/2026/pic.png)"
    );
    let bookmarks = Bookmarks::read(&notes.vault).unwrap();
    assert!(bookmarks.contains(&path("Archive/2026/Plan.md")));
    assert!(
        notes
            .text(".pitaya/bookmarks.json")
            .contains("\"note\": \"x\"")
    );
    assert!(
        !notes
            .folder
            .path()
            .join(".pitaya/cache/rename.json")
            .exists()
    );
}

#[test]
fn a_folder_note_keeps_the_name_of_its_folder() {
    let files = [
        ("Books/Books.md", "see [[Dune]]"),
        ("Books/Dune.md", "[up](Books.md)"),
        ("Home.md", "[[Books]]"),
        (".pitaya/bookmarks.json", "[\"Books/Books.md\"]"),
    ];
    let mut notes = Notes::new(&files);
    let moves = Moves::new(path("Books"), path("Novels"), &notes.vault.snapshot());
    let plan = notes.snapshot().plan_moves(&notes.vault, moves.clone());
    plan.unwrap().apply(&notes.vault).unwrap();
    assert_eq!(notes.text("Novels/Novels.md"), "see [[Dune]]");
    assert_eq!(notes.text("Novels/Dune.md"), "[up](Novels.md)");
    assert_eq!(notes.text("Home.md"), "[[Novels]]");
    let bookmarks = Bookmarks::read(&notes.vault).unwrap();
    assert!(bookmarks.contains(&path("Novels/Novels.md")));

    let plan = notes.snapshot().plan_moves(&notes.vault, moves.reversed());
    plan.unwrap().apply(&notes.vault).unwrap();
    assert_eq!(notes.text("Books/Dune.md"), "[up](Books.md)");
    assert_eq!(notes.text("Home.md"), "[[Books]]");

    // Another note has the name already.
    let files = [("Books/Books.md", "folder"), ("Books/Novels.md", "note")];
    let notes = Notes::new(&files);
    let moves = Moves::new(path("Books"), path("Novels"), &notes.vault.snapshot());
    moves.apply(&notes.vault).unwrap();
    assert_eq!(notes.text("Novels/Books.md"), "folder");
    assert_eq!(notes.text("Novels/Novels.md"), "note");
}

#[test]
fn keeps_the_encoding_of_the_file() {
    let mut notes = Notes::new(&[("Plan.md", ""), ("From.md", "\u{feff}a\r\n[[Plan]]\r\n")]);
    rename(&mut notes, "Plan.md", "Goals.md");
    assert_eq!(notes.text("From.md"), "\u{feff}a\r\n[[Goals]]\r\n");
}

#[test]
fn a_note_that_changed_since_the_plan_is_planned_again() {
    let mut notes = Notes::new(&[("Plan.md", ""), ("From.md", "[[Plan]]")]);
    let snapshot = notes.snapshot();
    let plan = snapshot
        .plan_rename(&notes.vault, &path("Plan.md"), &path("Goals.md"))
        .unwrap();
    assert_eq!(plan.edits().len(), 1);
    notes.save("From.md", "New text first [[Plan]]");
    let report = plan.apply(&notes.vault).unwrap();
    assert_eq!(report.updated, [path("From.md")]);
    assert_eq!(notes.text("From.md"), "New text first [[Goals]]");
}

#[test]
fn a_rename_that_cannot_happen_changes_nothing() {
    let mut notes = Notes::new(&[("Plan.md", ""), ("Goals.md", ""), ("From.md", "[[Plan]]")]);
    let snapshot = notes.snapshot();
    let taken = snapshot.plan_rename(&notes.vault, &path("Plan.md"), &path("Goals.md"));
    assert!(matches!(
        taken.err(),
        Some(RenameError::Vault(vault::Error::AlreadyExists(_)))
    ));
    let plan = snapshot
        .plan_rename(&notes.vault, &path("Plan.md"), &path("New.md"))
        .unwrap();
    notes.vault.create(&path("New.md"), "mine").unwrap();
    assert!(plan.apply(&notes.vault).is_err());
    assert_eq!(notes.text("From.md"), "[[Plan]]");
    assert_eq!(notes.text("New.md"), "mine");
    assert!(resume_rename(&notes.vault).unwrap().is_none());
}

fn journal(notes: &mut Notes) -> String {
    let snapshot = notes.snapshot();
    let plan = snapshot
        .plan_rename(&notes.vault, &path("Plan.md"), &path("Goals.md"))
        .unwrap();
    let hash = |text: &str| vault::Revision::of(text.as_bytes()).to_string();
    let edits: Vec<_> = plan
        .edits()
        .iter()
        .map(|edit| {
            let changes: Vec<_> = edit
                .patch()
                .replacements()
                .iter()
                .map(|change| {
                    format!(
                        "{{\"start\":{},\"end\":{},\"text\":\"{}\"}}",
                        change.range.start, change.range.end, change.text
                    )
                })
                .collect();
            format!(
                "{{\"path\":\"{}\",\"before\":\"{}\",\"after\":\"{}\",\"replacements\":[{}]}}",
                edit.path(),
                hash(edit.text()),
                hash(&edit.patch().apply(edit.text())),
                changes.join(",")
            )
        })
        .collect();
    format!(
        "{{\"version\":1,\"files\":{{\"from\":\"Plan.md\",\"to\":\"Goals.md\"}},\"notes\":[{}]}}",
        edits.join(",")
    )
}

#[test]
fn a_rename_that_was_interrupted_is_finished_later() {
    let files = [
        ("Plan.md", ""),
        ("Done.md", "[[Plan]]"),
        ("Open.md", "a [[Plan]] b"),
        ("Edited.md", "[[Plan]]"),
        (".pitaya/bookmarks.json", "[\"Plan.md\"]"),
    ];
    let mut notes = Notes::new(&files);
    let journal = journal(&mut notes);
    let place = ".pitaya/cache/rename.json";
    let write = |notes: &Notes, path: &str, text: &str| {
        fs::write(notes.folder.path().join(path), text).unwrap();
    };

    write(&notes, place, &journal);
    let blocked = notes
        .snapshot()
        .plan_rename(&notes.vault, &path("Open.md"), &path("Other.md"))
        .unwrap()
        .apply(&notes.vault);
    assert!(matches!(blocked, Err(RenameError::Unfinished)));

    let notes = notes.reopen();
    assert!(resume_rename(&notes.vault).unwrap().is_none());
    assert_eq!(notes.text("Open.md"), "a [[Plan]] b");
    assert!(!notes.folder.path().join(place).exists());

    write(&notes, place, &journal);
    fs::rename(
        notes.folder.path().join("Plan.md"),
        notes.folder.path().join("Goals.md"),
    )
    .unwrap();
    write(&notes, "Done.md", "[[Goals]]");
    write(&notes, "Edited.md", "[[Plan]] and more");
    let notes = notes.reopen();
    let report = resume_rename(&notes.vault).unwrap().unwrap();
    assert_eq!(notes.text("Done.md"), "[[Goals]]");
    assert_eq!(notes.text("Open.md"), "a [[Goals]] b");
    assert_eq!(notes.text("Edited.md"), "[[Plan]] and more");
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].path, path("Edited.md"));
    assert!(matches!(report.failed[0].reason, FailedEditReason::Changed));
    let bookmarks = Bookmarks::read(&notes.vault).unwrap();
    assert!(bookmarks.contains(&path("Goals.md")));
    assert!(resume_rename(&notes.vault).unwrap().is_none());
}

const DYING_VAULT: &str = "PITAYA_TEST_DYING_VAULT";
const MANY: usize = 200;

/// Not a test of its own: the test below runs it in another process and kills that.
#[test]
fn rename_in_a_process_that_dies() {
    let Some(folder) = env::var_os(DYING_VAULT) else {
        return;
    };
    let (vault, _events) = vault::Vault::open(folder).unwrap();
    let mut index = notes_index::Index::open(vault.clone(), &vault.snapshot()).unwrap();
    while index.read_batch() {}
    let snapshot = index.snapshot();
    let plan = snapshot.plan_rename(&vault, &path("Work"), &path("Done"));
    plan.unwrap().apply(&vault).unwrap();
}

#[test]
fn a_rename_survives_the_end_of_its_process() {
    let sources: Vec<_> = (0..MANY)
        .map(|number| format!("Note {number}.md"))
        .collect();
    let text = "before [[Work/Plan]] after";
    let mut files: Vec<_> = sources.iter().map(|path| (path.as_str(), text)).collect();
    files.push(("Work/Plan.md", ""));
    let mut finished_later = 0;
    for delay in [0, 1, 5, 20, 50, 100] {
        let folder = {
            let notes = Notes::new(&files);
            let Notes {
                folder,
                vault,
                events,
                index,
            } = notes;
            drop((vault, events, index));
            folder
        };
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "rename::rename_in_a_process_that_dies"])
            .env(DYING_VAULT, folder.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let journal = folder.path().join(".pitaya/cache/rename.json");
        while !journal.exists() && child.try_wait().unwrap().is_none() {
            thread::sleep(Duration::from_micros(200));
        }
        thread::sleep(Duration::from_millis(delay));
        child.kill().unwrap();
        child.wait().unwrap();

        let mut notes = Notes::open(folder);
        if let Some(report) = resume_rename(&notes.vault).unwrap() {
            assert!(report.failed.is_empty(), "{report:?}");
            finished_later += 1;
        }
        assert!(!journal.exists());
        let snapshot = notes.snapshot();
        let [plan] = ["Work/Plan.md", "Done/Plan.md"]
            .map(path)
            .into_iter()
            .filter(|plan| snapshot.note(plan).is_some())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let expected = format!("before [[{}]] after", plan.as_str().trim_end_matches(".md"));
        for source in &sources {
            assert_eq!(notes.text(source), expected);
        }
    }
    assert!(finished_later > 0);
}

#[test]
fn an_unreadable_journal_goes_away() {
    let mut notes = Notes::new(&[("Plan.md", ""), (".pitaya/cache/rename.json", "{\"vers")]);
    assert!(resume_rename(&notes.vault).unwrap().is_none());
    rename(&mut notes, "Plan.md", "Goals.md");
}

#[test]
fn a_heading_takes_its_links_along() {
    let mut notes = Notes::new(&[
        (
            "Plan.md",
            "# One\n## Goals ##\n[[#Goals]] [a](#Goals) [b](#^x)\n# Two\n## Later\n",
        ),
        (
            "From.md",
            "[[Plan#Goals|g]] [[Plan#One#Goals]] [g](Plan.md#Goals) [[Plan#Later]] [[Plan]]",
        ),
    ]);
    let mut change = |line: usize, text: &str| {
        let snapshot = notes.snapshot();
        let plan = snapshot
            .plan_heading_rename(&notes.vault, &path("Plan.md"), line, text)
            .unwrap();
        let report = plan.apply(&notes.vault).unwrap();
        assert!(
            report.failed.is_empty() && report.unwritable.is_empty(),
            "{report:?}"
        );
        (notes.text("Plan.md"), notes.text("From.md"))
    };
    let (plan, from) = change(1, "What: [[we]] want");
    assert_eq!(
        plan,
        "# One\n## What: [[we]] want ##\n[[#What: we want]] [a](#What%3A%20we%20want) [b](#^x)\n# Two\n## Later\n"
    );
    assert_eq!(
        from,
        "[[Plan#What: we want|g]] [[Plan#One#What: we want]] [g](Plan.md#What%3A%20we%20want) [[Plan#Later]] [[Plan]]"
    );
    let (_, from) = change(1, "Later");
    assert_eq!(
        from,
        "[[Plan#Later|g]] [[Plan#One#Later]] [g](Plan.md#Later) [[Plan#Two#Later]] [[Plan]]"
    );
}

#[test]
fn an_earlier_text_leads_to_where_the_notes_are_now() {
    let moves = [Move {
        from: path("Work/Plan.md"),
        to: path("Archive/Goals.md"),
    }];
    let mut notes = Notes::new(&[
        ("Archive/Goals.md", ""),
        ("Archive/Other.md", ""),
        ("From.md", ""),
    ]);
    let text = "[[Plan]] and [a](Work/Plan.md) and [[Other]]";
    let expected = "[[Goals]] and [a](Archive/Goals.md) and [[Other]]";
    let from = path("From.md");
    let follow = |notes: &mut Notes| notes.snapshot().follow_moves(&moves, &from, text);
    assert_eq!(follow(&mut notes), expected);

    let mut taken = Notes::new(&[
        ("Work/Plan.md", "another note"),
        ("Archive/Goals.md", ""),
        ("Archive/Other.md", ""),
        ("From.md", ""),
    ]);
    assert_eq!(follow(&mut taken), expected);
}

#[test]
fn an_earlier_text_follows_notes_that_took_the_places_of_others() {
    let step = |from: &str, to: &str| Move {
        from: path(from),
        to: path(to),
    };
    let follow = |files: &[&str], moves: &[Move], text: &str| {
        let mut all: Vec<_> = files.iter().map(|file| (*file, "")).collect();
        all.push(("From.md", ""));
        let mut notes = Notes::new(&all);
        let notes = notes.snapshot();
        notes.follow_moves(moves, &path("From.md"), text)
    };
    let text = "[[A]] [[C]] [a](A.md) [c](C.md)";
    let mut chain = [step("A.md", "B.md"), step("C.md", "A.md")];
    for _ in 0..2 {
        let after = follow(&["A.md", "B.md"], &chain, text);
        assert_eq!(after, "[[B]] [[A]] [a](B.md) [c](A.md)");
        chain.reverse();
    }
    let trade = [step("A.md", "B.md"), step("B.md", "A.md")];
    let after = follow(&["A.md", "B.md"], &trade, "[[A]] [[B]]");
    assert_eq!(after, "[[B]] [[A]]");
}

#[test]
fn a_canvas_follows_its_notes_and_keeps_the_rest_as_it_is() {
    let canvas = r##"{
  "made by": "another app",
  "nodes": [
    {"id":"a", "type":"file", "file":"Trip.md", "subpath":"#Day 1", "x":0, "y":0.50, "mine":[1]},
    {"id":"b","type":"text","text":"\u0041 \"[[Trip|go]]\"\n[x](Trip.md)","x":0},
    {"id":"c","type":"group","background":"img/lake.png","label":"[[Trip]]"},
    {"id":"d","type":"file","file":"Old/Trip.md"},
    {"id":"e","type":"text","text":"caf\u00e9"},
    5
  ]
}"##;
    let files = [
        ("Plan.canvas", canvas),
        ("Broken.canvas", "{\"nodes\": [{\"file\":\"Trip.md\""),
        ("Trip.md", "## Day 1\n"),
        ("img/lake.png", ""),
    ];
    let mut notes = Notes::new(&files);
    let snapshot = notes.snapshot();
    let backlinks = snapshot.backlinks(&path("Trip.md"));
    assert_eq!(backlinks.len(), 1);
    let lines: Vec<_> = backlinks[0].links.iter().map(|link| link.line).collect();
    assert_eq!(lines, [0, 1, 1]);
    assert_eq!(snapshot.notes().count(), 1);

    let report = rename(&mut notes, "Trip.md", "Plans/Sea trip.md");
    assert!(report.failed.is_empty() && report.unwritable.is_empty());
    rename(&mut notes, "img", "Pictures");
    let snapshot = notes.snapshot();
    let trip = path("Plans/Sea trip.md");
    let plan = snapshot.plan_heading_rename(&notes.vault, &trip, 0, "The \"first\" day");
    plan.unwrap().apply(&notes.vault).unwrap();

    let expected = canvas
        .replace("\"file\":\"Trip.md\"", "\"file\":\"Plans/Sea trip.md\"")
        .replace("#Day 1", "#The \\\"first\\\" day")
        .replace(
            "\\u0041 \\\"[[Trip|go]]\\\"\\n[x](Trip.md)",
            "A \\\"[[Sea trip|go]]\\\"\\n[x](Plans/Sea%20trip.md)",
        )
        .replace("img/lake.png", "Pictures/lake.png");
    assert_eq!(notes.text("Plan.canvas"), expected);
    assert_eq!(notes.text("Broken.canvas"), files[1].1);
}
