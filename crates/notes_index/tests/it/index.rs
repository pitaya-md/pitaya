use crate::common::{Notes, path};
use markdown::Date;
use notes_index::{LinkSyntax, Subpath};
use pretty_assertions::assert_eq;

#[test]
fn backlinks_follow_edits_new_notes_and_removals() {
    let mut notes = Notes::new(&[
        ("Home.md", "See [[Plan]] and [[Plan#Goals|the goals]].\n"),
        ("Work/Plan.md", "# Goals\n[[Home]]\n"),
        ("Work/Log.md", "[today](Plan.md) and [[Elsewhere]]\n"),
    ]);
    let sources = |snapshot: &notes_index::Snapshot, note: &str| -> Vec<String> {
        let links = snapshot.backlinks(&path(note));
        links.iter().map(|link| link.source.to_string()).collect()
    };
    let first = notes.snapshot();
    assert_eq!(sources(&first, "Work/Plan.md"), ["Home.md", "Work/Log.md"]);
    let backlinks = first.backlinks(&path("Work/Plan.md"));
    assert_eq!(backlinks[0].links.len(), 2);
    let link = &backlinks[0].links[1];
    assert_eq!(link.subpath, Some(Subpath::Heading("Goals")));
    assert_eq!(link.alias, Some("the goals"));
    assert_eq!(link.passage, "See [[Plan]] and [[Plan#Goals|the goals]].");
    assert_eq!(&link.passage[link.mark.clone().unwrap()], "Plan");
    assert_eq!(backlinks[1].links[0].syntax, LinkSyntax::Markdown);

    notes.save("Home.md", "Nothing here\n");
    notes.vault.create(&path("Plan.md"), "").unwrap();
    let second = notes.snapshot();
    assert_eq!(sources(&second, "Work/Plan.md"), ["Work/Log.md"]);
    assert_eq!(sources(&first, "Work/Plan.md"), ["Home.md", "Work/Log.md"]);

    notes.vault.delete(&path("Work/Log.md")).unwrap();
    assert_eq!(sources(&notes.snapshot(), "Work/Plan.md"), [""; 0]);
}

#[test]
fn markdown_links_start_from_the_folder_of_their_note() {
    let mut notes = Notes::new(&[
        ("a/Note.md", ""),
        ("b/Note.md", ""),
        ("b/With space.md", ""),
        (
            "b/From.md",
            "[1](Note.md) [2](../a/Note.md) [3](/a/Note.md) [4](With%20space.md#Part) \
             [5](<With space.md>) [6](https://example.com/Note.md) [7](#Here) ![8](../pic.png)\n\n\
             [ref]: ../a/Note\n",
        ),
        ("pic.png", ""),
    ]);
    let snapshot = notes.snapshot();
    let from = path("b/From.md");
    let note = snapshot.note(&from).unwrap();
    let found: Vec<_> = note
        .links()
        .map(|link| snapshot.follow(&link, &from).unwrap().to_string())
        .collect();
    assert_eq!(
        found,
        [
            "b/Note.md",
            "a/Note.md",
            "a/Note.md",
            "b/With space.md",
            "b/With space.md",
            "b/From.md",
            "pic.png",
            "a/Note.md",
        ]
    );
    let follow = |destination| snapshot.follow_destination(destination, &from);
    assert_eq!(follow("With%20space.md#x"), Some(&path("b/With space.md")));
    assert_eq!(follow("https://example.com"), None);
}

#[test]
fn a_folder_moves_with_its_notes() {
    let mut notes = Notes::new(&[
        ("Work/Plan.md", "#plan [[Home]]\n- [ ] Ship 📅 2026-10-01\n"),
        ("Work/deep/Log.md", "[[Plan]] #log\n"),
        ("Home.md", "[[Work/Plan]]\n"),
    ]);
    notes.snapshot();
    notes
        .vault
        .rename(&path("Work"), &path("Archive/2026"))
        .unwrap();
    let snapshot = notes.snapshot();
    assert_eq!(snapshot.waiting(), 0);
    assert!(snapshot.note(&path("Work/Plan.md")).is_none());
    assert_eq!(
        snapshot.notes_with_tag("log"),
        [&path("Archive/2026/deep/Log.md")]
    );
    let backlinks = snapshot.backlinks(&path("Archive/2026/Plan.md"));
    assert_eq!(backlinks.len(), 2);
    let tasks: Vec<_> = snapshot.tasks().map(|found| found.path.clone()).collect();
    assert_eq!(tasks, [path("Archive/2026/Plan.md")]);
}

#[test]
fn tasks_come_from_notes_and_the_inbox() {
    let mut notes = Notes::new(&[
        (
            "Plan.md",
            "- [ ] Late 📅 2026-10-01\n- [ ] Now 📅 2026-10-05 09:30 🔁 every week\n\
             - [x] Done ✅ 2026-10-05\n- [ ] Someday ^id\n",
        ),
        (".pitaya/inbox.md", "- [ ] From the phone 📅 2026-10-09\n"),
    ]);
    let today = Date::new(2026, 10, 5).unwrap();
    let snapshot = notes.snapshot();
    let groups = snapshot.group_tasks(today);
    let titles = |tasks: &[notes_index::NoteTask<'_>]| -> Vec<String> {
        tasks
            .iter()
            .map(|found| found.task.title.to_owned())
            .collect()
    };
    assert_eq!(titles(&groups.overdue), ["Late"]);
    assert_eq!(titles(&groups.today), ["Now"]);
    assert_eq!(titles(&groups.completed_today), ["Done"]);
    assert_eq!(titles(&groups.undated), ["Someday"]);
    assert_eq!(titles(&groups.upcoming), ["From the phone"]);
    assert_eq!(groups.upcoming[0].path, &path(".pitaya/inbox.md"));

    let earlier = groups.today[0].task.clone();
    notes.save(
        "Plan.md",
        "New line\n\n- [ ] Now 📅 2026-10-06 09:30 🔁 every week\n",
    );
    let after = notes.snapshot();
    let task = after.note(&path("Plan.md")).unwrap().find_task(&earlier);
    assert_eq!(task.map(|task| task.line), Some(2));
}

#[test]
fn a_saved_index_only_reads_what_changed() {
    let mut notes = Notes::new(&[
        ("Plan.md", "#one [[Log]] ^here\n\n[a]: Log.md\n"),
        (
            "Log.md",
            "---\nsize: 1.5\nnested: {a: [1, true, null]}\n---\n# Title\n- [ ] A 📅 2026-10-01 ⏰ 09:00 🔁 every month on the 3rd when done\n",
        ),
    ]);
    let before = notes.snapshot();
    notes.index.save().unwrap();
    std::fs::write(notes.folder.path().join("New.md"), "[[Plan]]").unwrap();

    let folder = notes.folder;
    drop((notes.vault, notes.events, notes.index));
    let (vault, _events) = vault::Vault::open(folder.path()).unwrap();
    let mut index = notes_index::Index::open(vault.clone(), &vault.snapshot()).unwrap();
    let snapshot = index.snapshot();
    assert_eq!(snapshot.waiting(), 1);
    for note in ["Plan.md", "Log.md"] {
        assert_eq!(snapshot.note(&path(note)), before.note(&path(note)));
    }
    assert!(!index.read_batch());
    assert_eq!(index.snapshot().backlinks(&path("Plan.md")).len(), 1);
}
