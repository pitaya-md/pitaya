#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

use import::{
    Import, ImportError, Incoming, Progress, Record, Target, Tree, TreeError, record_move,
};
use notes_index::{Index, Snapshot};
use pretty_assertions::assert_eq;
use vault::{Vault, VaultPath};

struct File(VaultPath);

impl Incoming for File {
    fn path(&self) -> &VaultPath {
        &self.0
    }
}

fn path(text: &str) -> VaultPath {
    VaultPath::parse(text).unwrap()
}

fn index(vault: &Vault) -> Snapshot {
    let mut index = Index::open(vault.clone(), &vault.snapshot()).unwrap();
    while index.read_batch() {}
    index.snapshot()
}

/// Imports 40 notes, each with a picture that two of them show. It is cancelled at the note
/// `stop_at`.
fn import(vault: &Vault, records: &Path, stop_at: Option<&str>) -> Import {
    let target = Target {
        vault: vault.clone(),
        index: index(vault),
        folder: path("In"),
        record: Record::read(&records.join("app.jsonl"), "one").unwrap(),
        progress: Arc::new(Progress::default()),
    };
    let notes = (0..40).map(|note| format!("n{note}.md"));
    let pictures = (0..20).map(|picture| format!("Files/p{picture}.png"));
    let files: Vec<_> = notes.chain(pictures).map(|it| File(path(&it))).collect();
    let plan = target.plan(&files).unwrap();
    let written = Mutex::new(Vec::new());
    let write = |file: &File, location: &Path| {
        let name = file.0.as_str();
        written.lock().unwrap().push(name.to_owned());
        if stop_at == Some(name) {
            target.progress.cancel();
        }
        let number = name.strip_prefix('n').and_then(|it| it.strip_suffix(".md"));
        let text = number.map_or("picture".to_owned(), |number| {
            format!("![[p{}.png]]", number.parse::<usize>().unwrap() / 2)
        });
        fs::write(location, &text).map_err(|error| ImportError::write(location, error))?;
        Ok(Ok(((), plan.links.attachments(&file.0, &text))))
    };
    let (mut import, _) = target.bring(&plan, &files, &[], write).unwrap();
    import.report("App", "", &target);
    let mut written = written.into_inner().unwrap();
    let count = written.len();
    written.sort();
    written.dedup();
    assert_eq!(written.len(), count, "no file is written twice");
    import
}

#[test]
fn a_cancelled_import_keeps_whole_notes_and_the_next_one_brings_the_rest() {
    let folder = tempfile::tempdir().unwrap();
    let records = tempfile::tempdir().unwrap();
    let (vault, _events) = Vault::open(folder.path()).unwrap();

    let first = import(&vault, records.path(), Some("n30.md"));
    assert!(matches!(first.stopped, Some(ImportError::Cancelled)));
    assert!(first.notes > 0 && first.missing.contains(&"n30.md".to_owned()));
    assert_eq!(first.notes + first.attachments + first.missing.len(), 60);
    let report = fs::read_to_string(folder.path().join("In/App import.md")).unwrap();
    assert!(report.contains("## Still missing") && report.contains("- `n30.md`"));
    let has = |path: &str| folder.path().join("In").join(path).is_file();
    for note in (0..40).filter(|note| has(&format!("n{note}.md"))) {
        assert!(has(&format!("Files/p{}.png", note / 2)), "n{note}.md");
    }

    let here: Vec<_> = (0..40).filter(|note| has(&format!("n{note}.md"))).collect();
    let [moved, deleted] = [here[0], here[1]].map(|note| format!("n{note}.md"));
    let from = path(&format!("In/{moved}"));
    vault.rename(&from, &path("Mine.md")).unwrap();
    record_move(records.path(), &from, &path("Mine.md")).unwrap();
    vault.delete(&path(&format!("In/{deleted}"))).unwrap();
    let second = import(&vault, records.path(), None);
    assert!(second.stopped.is_none() && second.missing.is_empty());
    assert_eq!(second.came_back, 1);
    assert_eq!(second.here, first.notes + first.attachments - 1);
    assert_eq!(second.here + second.notes + second.attachments, 60);
    assert!(!has(&moved) && has(&deleted) && !has("n2 2.md"));

    let third = import(&vault, records.path(), None);
    assert_eq!((third.here, third.notes, third.report), (60, 0, None));
}

#[test]
fn a_folder_of_markdown_comes_with_its_files_and_links() {
    let [theirs, ours, record] = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let write = |path: &str, text: &str| {
        let location = theirs.path().join(path);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
    };
    write("Attachments/sea blue.png", "png");
    let ours_root = ours.path();
    fs::write(ours_root.join("Trip.md"), "another").unwrap();
    let (vault, _) = Vault::open(ours_root).unwrap();
    let bring = |tree: &Tree| {
        let record = record.path().join("app.jsonl");
        let target = Target {
            vault: vault.clone(),
            index: index(&vault),
            folder: path("Apple Notes"),
            record: Record::read(&record, "").unwrap(),
            progress: Arc::new(Progress::default()),
        };
        tree.bring("Apple Notes", &target).unwrap()
    };
    assert!(matches!(
        Tree::read_notes_for(theirs.path(), ours_root),
        Err(TreeError::NoNotes)
    ));

    let text = "# Plan\n\n![](Attachments/sea%20blue.png)\n\n[trip](../Trips/Trip.md) [[Trip]]\n";
    write("Plans/Plan.md", &text.replace("(Att", "(../Att"));
    write("Trips/Trip.md", "Go");
    let tree = Tree::read_notes_for(theirs.path(), ours_root).unwrap();
    let first = bring(&tree);
    assert_eq!((first.notes, first.attachments), (2, 1));
    let read = |path: &str| fs::read_to_string(ours_root.join("Apple Notes").join(path)).unwrap();
    assert_eq!(read("Attachments/sea blue.png"), "png");
    assert_eq!(
        read("Plans/Plan.md"),
        "# Plan\n\n![](../Attachments/sea%20blue.png)\n\n[trip](../Trips/Trip.md) [[Trips/Trip]]\n"
    );
    let again = bring(&tree);
    assert_eq!((again.notes, again.attachments, again.here), (0, 0, 3));
}
