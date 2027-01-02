use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::{
    Change, Error, FileName, Origin, Revision, StatePath, TrashedContent, Vault, VaultEvent,
    VaultPath,
};

const PATIENCE: Duration = Duration::from_secs(20);

struct Fixture {
    vault: Vault,
    events: Receiver<VaultEvent>,
    folder: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(prepare: impl FnOnce(&Path)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        prepare(folder.path());
        let (vault, stream) = Vault::open(folder.path()).unwrap();
        let (sender, events) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(event) = stream.recv_blocking() {
                if sender.send(event).is_err() {
                    break;
                }
            }
        });
        Self {
            vault,
            events,
            folder,
        }
    }

    fn write(&self, relative: &str, content: &str) {
        fs::write(self.folder.path().join(relative), content).unwrap();
    }

    fn on_disk(&self, relative: &str) -> String {
        fs::read_to_string(self.folder.path().join(relative)).unwrap()
    }

    /// Waits until every change made on disk so far has been reported, by making one more.
    fn external_changes(&self) -> Vec<Change> {
        let marker = tempfile::Builder::new()
            .prefix("marker")
            .tempfile_in(self.folder.path())
            .unwrap();
        let name = marker.path().file_name().unwrap().to_str().unwrap();
        let mut found = Vec::new();
        loop {
            let event = self.events.recv_timeout(PATIENCE).unwrap();
            let VaultEvent::Changed {
                origin: Origin::External,
                changes,
                ..
            } = event
            else {
                continue;
            };
            let is_last = changes
                .iter()
                .any(|change| matches!(change, Change::Added(entry) if entry.name() == name));
            found.extend(changes.into_iter().filter(|change| match change {
                Change::Added(entry) | Change::Removed(entry) | Change::Modified { entry, .. } => {
                    !entry.name().starts_with("marker")
                }
                Change::Renamed { .. } => true,
            }));
            if is_last {
                return found;
            }
        }
    }

    fn paths(&self) -> Vec<String> {
        self.vault
            .snapshot()
            .entries()
            .map(|entry| entry.path().to_string())
            .collect()
    }
}

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

fn ignores_case(folder: &Path) -> bool {
    folder.join(".PITAYA").exists()
}

#[test]
fn hidden_files_are_in_the_index_only_when_asked_for() {
    let fixture = Fixture::with(|root| {
        for folder in [".git", ".drafts"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        for file in ["a.md", ".b.md", ".DS_Store", ".git/HEAD", ".drafts/c.md"] {
            fs::write(root.join(file), "").unwrap();
        }
    });
    assert_eq!(fixture.paths(), ["a.md"]);

    fixture.vault.show_hidden_files(true).unwrap();
    assert_eq!(
        fixture.paths(),
        [".drafts", ".drafts/c.md", ".b.md", "a.md"]
    );
    fs::write(fixture.folder.path().join(".drafts/d.md"), "").unwrap();
    fs::write(fixture.folder.path().join(".git/index"), "").unwrap();
    fixture.vault.rescan().unwrap();
    assert!(fixture.vault.snapshot().contains(&path(".drafts/d.md")));
    fixture.vault.create(&path(".e.md"), "").unwrap();
    assert!(fixture.vault.snapshot().contains(&path(".e.md")));

    fixture.vault.show_hidden_files(false).unwrap();
    assert_eq!(fixture.paths(), ["a.md"]);
    assert_eq!(fixture.on_disk(".drafts/c.md"), "");
}

#[cfg(unix)]
#[test]
fn symbolic_links_never_lead_out_of_the_vault() {
    use crate::SkipReason;

    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    let fixture = Fixture::with(|root| {
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.md"), root.join("file.md")).unwrap();
        fs::write(root.join("own.md"), "own").unwrap();
    });
    let vault = &fixture.vault;

    assert_eq!(fixture.paths(), ["own.md"]);
    let Ok(VaultEvent::Skipped(skipped)) = fixture.events.recv_timeout(PATIENCE) else {
        panic!("links are not reported");
    };
    assert_eq!(skipped.len(), 2);
    assert!(
        skipped
            .iter()
            .all(|skipped| skipped.reason == SkipReason::Symlink)
    );

    assert!(matches!(vault.list(&path("link")), Err(Error::Symlink(_))));
    let listed = vault.list(&VaultPath::root()).unwrap();
    let listed: Vec<_> = listed.iter().map(crate::Entry::name).collect();
    assert_eq!(listed, [".pitaya", "own.md"]);

    let base = Revision::of(b"secret");
    for link in ["link/secret.md", "file.md"].map(path) {
        assert!(matches!(vault.read(&link), Err(Error::Symlink(_))));
        assert!(matches!(vault.locate(&link), Err(Error::Symlink(_))));
        assert!(matches!(vault.stat(&link), Err(Error::Symlink(_))));
        assert!(matches!(
            vault.edit(&link, base, "x"),
            Err(Error::Symlink(_))
        ));
        assert!(matches!(vault.delete(&link), Err(Error::Symlink(_))));
        assert!(matches!(
            vault.rename(&link, &path("x.md")),
            Err(Error::Symlink(_))
        ));
    }
    for target in ["link/new.md", "link/a/new.md"].map(path) {
        assert!(matches!(vault.create(&target, "x"), Err(Error::Symlink(_))));
        assert!(matches!(
            vault.create_folder(&target),
            Err(Error::Symlink(_))
        ));
        assert!(matches!(
            vault.rename(&path("own.md"), &target),
            Err(Error::Symlink(_))
        ));
    }
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(outside.path().join("secret.md")).unwrap(),
        "secret"
    );
}

#[test]
fn the_vault_protects_its_own_files() {
    let fixture = Fixture::new();
    for owned in [
        ".pitaya",
        ".pitaya/vault.json",
        ".PITAYA/cache/vault.lock",
        ".pitaya/trash/x",
    ] {
        assert!(
            matches!(fixture.vault.delete(&path(owned)), Err(Error::Reserved(_))),
            "{owned}"
        );
        assert!(matches!(
            fixture.vault.create(&path(owned), ""),
            Err(Error::Reserved(_))
        ));
    }
    assert!(matches!(
        fixture.vault.delete(&VaultPath::root()),
        Err(Error::Reserved(_))
    ));
}

#[test]
fn an_edit_based_on_a_stale_revision_is_a_conflict() {
    let fixture = Fixture::with(|root| fs::write(root.join("note.md"), "one").unwrap());
    let note = fixture.vault.read(&path("note.md")).unwrap();
    fixture.write("note.md", "two, from elsewhere");

    let error = fixture
        .vault
        .edit(&note.path, note.revision, "mine")
        .unwrap_err();
    let Error::Conflict {
        expected, current, ..
    } = error
    else {
        panic!("{error}");
    };
    assert_eq!(expected, note.revision);
    assert_eq!(fixture.on_disk("note.md"), "two, from elsewhere");

    fixture.vault.edit(&note.path, current, "merged").unwrap();
    assert_eq!(fixture.on_disk("note.md"), "merged");
}

#[test]
fn concurrent_writers_lose_nothing() {
    const WRITERS: usize = 4;
    const LINES: usize = 8;

    let fixture = Fixture::new();
    let shared = path("shared.md");
    fixture.vault.create(&shared, "").unwrap();
    thread::scope(|scope| {
        for writer in 0..WRITERS {
            let (vault, shared) = (&fixture.vault, &shared);
            scope.spawn(move || {
                let own = path(&format!("folder/{writer}.md"));
                let mut revision = vault.create(&own, "").unwrap().revision;
                let mut text = String::new();
                for line in 0..LINES {
                    text.push_str(&format!("{writer}:{line}\n"));
                    revision = vault.edit(&own, revision, &text).unwrap().revision;
                    loop {
                        let note = vault.read(shared).unwrap();
                        let text = format!("{}{writer}:{line}\n", note.text);
                        match vault.edit(shared, note.revision, &text) {
                            Err(Error::Conflict { .. }) => {}
                            saved => break drop(saved.unwrap()),
                        }
                    }
                }
            });
        }
    });

    let mut lines: Vec<_> = fixture
        .on_disk("shared.md")
        .lines()
        .map(str::to_owned)
        .collect();
    lines.sort_unstable();
    let expected: Vec<_> = (0..WRITERS)
        .flat_map(|writer| (0..LINES).map(move |line| format!("{writer}:{line}")))
        .collect();
    assert_eq!(lines, expected);
    for writer in 0..WRITERS {
        assert_eq!(
            fixture
                .on_disk(&format!("folder/{writer}.md"))
                .lines()
                .count(),
            LINES
        );
    }
    assert_eq!(fixture.paths().len(), WRITERS + 2);
}

#[test]
fn own_writes_do_not_come_back_as_external_changes() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    let created = vault.create(&path("new/a.md"), "a").unwrap();
    let edited = vault.edit(&created.path, created.revision, "b").unwrap();
    vault.edit(&created.path, edited.revision, "c").unwrap();
    vault.rename(&created.path, &path("new/b.md")).unwrap();
    vault.rename(&path("new"), &path("moved")).unwrap();
    vault.duplicate(&path("moved/b.md"), |bytes| bytes).unwrap();
    let trashed = vault.delete(&path("moved/b.md")).unwrap();
    vault.restore(&trashed).unwrap();
    vault.create_folder(&path("empty")).unwrap();

    assert_eq!(fixture.external_changes(), []);
    let mut paths = fixture.paths();
    paths.retain(|path| !path.starts_with("marker"));
    assert_eq!(paths, ["empty", "moved", "moved/b (copy).md", "moved/b.md"]);
}

#[test]
fn changes_by_other_programs_are_reported() {
    let other = tempfile::tempdir().unwrap();
    fs::create_dir_all(other.path().join("moved/deep")).unwrap();
    fs::write(other.path().join("moved/deep/x.md"), "x").unwrap();
    let fixture = Fixture::with(|root| {
        fs::write(root.join("edited.md"), "one").unwrap();
        fs::write(root.join("deleted.md"), "one").unwrap();
    });
    let own = fixture.vault.create(&path("own.md"), "own").unwrap();

    fixture.write("edited.md", "three");
    fixture.write("own.md", "not own");
    fs::remove_file(fixture.folder.path().join("deleted.md")).unwrap();
    fs::rename(
        other.path().join("moved"),
        fixture.folder.path().join("moved"),
    )
    .unwrap();

    let mut changes: Vec<_> = fixture
        .external_changes()
        .into_iter()
        .map(|change| match change {
            Change::Added(entry) => format!("added {}", entry.path()),
            Change::Modified { entry, .. } => format!("modified {}", entry.path()),
            Change::Removed(entry) => format!("removed {}", entry.path()),
            Change::Renamed { from, to } => format!("renamed {from} {to}"),
        })
        .collect();
    changes.sort_unstable();
    changes.dedup();
    assert_eq!(
        changes,
        [
            "added moved",
            "added moved/deep",
            "added moved/deep/x.md",
            "modified edited.md",
            "modified own.md",
            "removed deleted.md",
        ]
    );
    assert!(matches!(
        fixture.vault.edit(&own.path, own.revision, "mine"),
        Err(Error::Conflict { .. })
    ));
}

#[test]
fn local_changes_reach_the_receiver_in_order() {
    let fixture = Fixture::new();
    let saved = fixture.vault.create(&path("a/b.md"), "1").unwrap();
    let edited = fixture
        .vault
        .edit(&saved.path, saved.revision, "2")
        .unwrap();

    let mut versions = Vec::new();
    let mut seen = Vec::new();
    while seen.len() < 3 {
        if let VaultEvent::Changed {
            origin,
            changes,
            snapshot,
        } = fixture.events.recv_timeout(PATIENCE).unwrap()
        {
            assert_eq!(origin, Origin::Local);
            versions.push(snapshot.version());
            seen.extend(changes);
        }
    }
    assert!(versions.is_sorted());
    assert!(matches!(&seen[0], Change::Added(entry) if entry.path().as_str() == "a"));
    assert!(matches!(&seen[1], Change::Added(entry) if entry.path() == &saved.path));
    assert!(matches!(
        &seen[2],
        Change::Modified { revision: Some(revision), .. } if *revision == edited.revision
    ));
}

#[test]
fn a_rename_never_replaces_another_file() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    vault.create(&path("a.md"), "a").unwrap();
    vault.create(&path("folder/b.md"), "b").unwrap();
    fixture.write("unseen.md", "unseen");

    for target in ["folder/b.md", "folder", "unseen.md"].map(path) {
        assert!(matches!(
            vault.rename(&path("a.md"), &target),
            Err(Error::AlreadyExists(_))
        ));
    }
    assert!(matches!(
        vault.rename(&path("folder"), &path("folder/inner")),
        Err(Error::IntoItself { .. })
    ));
    assert!(matches!(
        vault.rename(&path("missing.md"), &path("x.md")),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        vault.create(&path("a.md"), "x"),
        Err(Error::AlreadyExists(_))
    ));
    assert_eq!(fixture.on_disk("a.md"), "a");
    assert_eq!(fixture.on_disk("folder/b.md"), "b");
    assert_eq!(fixture.on_disk("unseen.md"), "unseen");
}

#[test]
fn a_rename_can_change_only_the_case() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    vault.create(&path("folder/note.md"), "text").unwrap();
    vault
        .rename(&path("folder/note.md"), &path("folder/Note.md"))
        .unwrap();
    vault.rename(&path("folder"), &path("Folder")).unwrap();

    assert_eq!(fixture.paths(), ["Folder", "Folder/Note.md"]);
    let names = |folder: &str| -> Vec<_> {
        fs::read_dir(fixture.folder.path().join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with('.'))
            .collect()
    };
    assert_eq!(names(""), ["Folder"]);
    assert_eq!(names("Folder"), ["Note.md"]);
    assert_eq!(fixture.external_changes(), []);
}

#[test]
fn one_file_has_one_path_where_case_does_not_matter() {
    let fixture = Fixture::new();
    if !ignores_case(fixture.folder.path()) {
        return;
    }
    let vault = &fixture.vault;
    let saved = vault.create(&path("Folder/Note.md"), "text").unwrap();
    assert_eq!(
        vault.read(&path("folder/note.MD")).unwrap().path,
        saved.path
    );
    assert!(matches!(
        vault.create(&path("FOLDER/NOTE.md"), "x"),
        Err(Error::AlreadyExists(_))
    ));

    let root = fixture.folder.path();
    fs::rename(root.join("Folder/Note.md"), root.join("Folder/nOTE.md")).unwrap();
    assert_eq!(
        fixture.external_changes(),
        [Change::Renamed {
            from: path("Folder/Note.md"),
            to: path("Folder/nOTE.md"),
        }]
    );
}

#[test]
fn names_on_disk_may_be_decomposed() {
    let fixture = Fixture::with(|root| fs::write(root.join("cafe\u{301}.md"), "one").unwrap());
    let note = fixture.vault.read(&path("caf\u{e9}.md")).unwrap();
    fixture
        .vault
        .edit(&note.path, note.revision, "two")
        .unwrap();
    assert_eq!(fixture.on_disk("cafe\u{301}.md"), "two");
    assert_eq!(fixture.paths(), ["caf\u{e9}.md"]);
}

#[test]
fn an_edit_keeps_permissions_dates_and_line_endings() {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::with(|root| {
        let location = root.join("note.md");
        fs::write(&location, "one\r\ntwo\r\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(&location, fs::Permissions::from_mode(0o640)).unwrap();
    });
    let location = fixture.folder.path().join("note.md");
    let created = |location: &Path| fs::metadata(location).unwrap().created().ok();
    let before = created(&location);

    let note = fixture.vault.read(&path("note.md")).unwrap();
    let saved = fixture
        .vault
        .edit(&note.path, note.revision, "one\nthree\n")
        .unwrap();

    assert_eq!(fixture.on_disk("note.md"), "one\r\nthree\r\n");
    assert_eq!(saved.revision, Revision::of(b"one\r\nthree\r\n"));
    #[cfg(unix)]
    {
        let mode = fs::metadata(&location).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    if cfg!(target_vendor = "apple") {
        assert_eq!(created(&location), before);
    }
}

#[test]
fn a_byte_order_mark_is_kept_on_disk_and_out_of_the_text() {
    let fixture = Fixture::with(|root| {
        fs::write(root.join("note.md"), "\u{feff}---\r\na: 1\r\n---\r\n").unwrap();
    });
    let note = fixture.vault.read(&path("note.md")).unwrap();
    assert_eq!(&*note.text, "---\r\na: 1\r\n---\r\n");

    let unchanged = fixture.vault.edit(&note.path, note.revision, &note.text);
    assert_eq!(unchanged.unwrap().revision, note.revision);

    let saved = fixture
        .vault
        .edit(&note.path, note.revision, "---\na: 2\n---\n")
        .unwrap();
    assert_eq!(fixture.on_disk("note.md"), "\u{feff}---\r\na: 2\r\n---\r\n");
    assert_eq!(
        fixture.vault.read(&note.path).unwrap().revision,
        saved.revision
    );
}

#[test]
fn a_read_only_note_is_not_written() {
    let fixture = Fixture::with(|root| {
        let location = root.join("note.md");
        fs::write(&location, "one").unwrap();
        let mut permissions = fs::metadata(&location).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&location, permissions).unwrap();
    });
    let note = fixture.vault.read(&path("note.md")).unwrap();
    assert!(
        fixture
            .vault
            .edit(&note.path, note.revision, "two")
            .is_err()
    );
    assert_eq!(fixture.on_disk("note.md"), "one");
}

#[test]
fn only_sync_writes_what_a_person_may_not() {
    let fixture = Fixture::with(|root| {
        for (folder, note) in [("shared", "a.md"), ("mine", "b.md")] {
            fs::create_dir(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(note), "old").unwrap();
        }
    });
    let vault = &fixture.vault;
    vault.set_permission(Some(|path: &VaultPath| path.is_within(&self::path("mine"))));
    let refused = |result: crate::Result<()>, at: &str| match result {
        Err(Error::ReadOnly(found)) => assert_eq!(found, path(at)),
        other => panic!("{at}: {other:?}"),
    };
    let base = vault.read(&path("shared/a.md")).unwrap().revision;
    let edited = vault.save_typing(&path("shared/a.md"), base, "changed");
    refused(edited.map(drop), "shared/a.md");
    refused(
        vault.create(&path("shared/new.md"), "").map(drop),
        "shared/new.md",
    );
    refused(vault.delete(&path("shared")).map(drop), "shared/a.md");
    let out = vault.rename(&path("shared"), &path("mine/shared"));
    refused(out.map(drop), "shared/a.md");
    let into = vault.rename(&path("mine/b.md"), &path("shared/b.md"));
    refused(into.map(drop), "shared/b.md");
    vault.create(&path("mine/new.md"), "").unwrap();
    vault.create(&path(".pitaya/themes/x.css"), "").unwrap();

    let sync = vault.for_sync().downgrade().upgrade().unwrap();
    sync.edit(&path("shared/a.md"), base, "from the server")
        .unwrap();
    vault.set_permission(None::<fn(&VaultPath) -> bool>);
    vault.delete(&path("shared")).unwrap();
}

#[test]
fn nothing_comes_back_or_moves_to_where_a_person_may_only_read() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    let refused = |result: crate::Result<()>, at: &str| match result {
        Err(Error::ReadOnly(found)) => assert_eq!(found, path(at)),
        other => panic!("{at}: {other:?}"),
    };
    vault.create(&path("shared/a.md"), "a").unwrap();
    vault.create(&path("other/sub/c.md"), "c").unwrap();
    let note = vault.delete(&path("shared/a.md")).unwrap();
    vault.create(&path("shared/b.md"), "b").unwrap();
    let folder = vault.delete(&path("shared")).unwrap();
    let draft = vault.keep_draft(&path("shared/a.md"), None, "draft");
    let draft = draft.unwrap();

    vault.set_permission(Some(|path: &VaultPath| {
        !path.as_str().starts_with("shared/") && !path.as_str().starts_with("new/sub/")
    }));
    refused(vault.restore(&note).map(drop), "shared/a.md");
    refused(vault.restore(&folder).map(drop), "shared/b.md");
    let recovered = vault.restore_recovered(&draft, &path("shared/a.md"));
    refused(recovered.map(drop), "shared/a.md");
    refused(vault.create_folder(&path("shared/new")), "shared/new");
    let moved = vault.rename(&path("other"), &path("new"));
    refused(moved.map(drop), "new/sub/c.md");
    let imported = vault.import_folder(&path("shared"), |folder| {
        fs::write(folder.join("d.md"), "d").unwrap();
        Ok::<_, Error>(())
    });
    refused(imported, "shared/d.md");
    assert_eq!(vault.trash().unwrap().len(), 2);
    assert_eq!(vault.read_recovered(&draft).unwrap(), b"draft");
    assert_eq!(fixture.on_disk("other/sub/c.md"), "c");

    vault.set_permission(None::<fn(&VaultPath) -> bool>);
    assert_eq!(vault.restore(&folder).unwrap(), path("shared"));
    assert_eq!(vault.restore(&note).unwrap(), path("shared/a.md"));
}

#[test]
fn files_that_arrive_together_are_told_together_and_replace_nothing() {
    let fixture = Fixture::with(|root| fs::write(root.join("mine.md"), "mine").unwrap());
    let vault = &fixture.vault;
    let arrivals = vault.arrivals().unwrap();
    let files = [
        "In/Deep/a.md",
        "In/b.md",
        "mine.md",
        ".pitaya/c.md",
        "In/b.md",
    ];
    let files = files.map(|to| {
        let location = arrivals.next_location();
        fs::write(&location, to).unwrap();
        (location, path(to))
    });
    let placed = arrivals.place(&files);
    assert!(matches!(
        &placed[..],
        [
            Ok(()),
            Ok(()),
            Err(Error::AlreadyExists(_)),
            Err(Error::Reserved(_)),
            Err(Error::AlreadyExists(_)),
        ]
    ));
    let Ok(VaultEvent::Changed { snapshot, .. }) = fixture.events.recv_timeout(PATIENCE) else {
        panic!("nobody was told");
    };
    assert!(snapshot.contains(&path("In/Deep/a.md")) && snapshot.contains(&path("In/b.md")));
    assert_eq!(fixture.on_disk("In/b.md"), "In/b.md");
    assert_eq!(fixture.on_disk("mine.md"), "mine");
    drop(arrivals);
    assert!(!vault.location().join(".pitaya/cache/arrivals").exists());
}

#[test]
fn binary_files_are_not_text() {
    let fixture = Fixture::with(|root| fs::write(root.join("image.png"), [0xFF, 0]).unwrap());
    let image = path("image.png");
    assert!(matches!(fixture.vault.read(&image), Err(Error::NotUtf8(_))));
    let blob = fixture.vault.read_bytes(&image).unwrap();
    fixture
        .vault
        .replace(&image, blob.revision, &[1, 2])
        .unwrap();
    assert_eq!(fixture.vault.read_bytes(&image).unwrap().bytes, [1, 2]);
}

#[test]
fn deleted_items_can_be_restored() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    vault.create(&path("folder/a.md"), "first").unwrap();
    let folder = vault.delete(&path("folder")).unwrap();
    assert_eq!(fixture.paths(), [""; 0]);

    let files = TrashedContent::Folder(vec!["a.md".to_owned()]);
    assert_eq!(vault.read_trashed(&folder).unwrap(), files);

    vault.create(&path("folder/b.md"), "second").unwrap();
    assert_eq!(vault.restore(&folder).unwrap(), path("folder 2"));
    assert_eq!(fixture.on_disk("folder 2/a.md"), "first");
    assert_eq!(vault.trash().unwrap(), []);

    let note = vault.delete(&path("folder/b.md")).unwrap();
    let text = TrashedContent::File(b"second".to_vec());
    assert_eq!(vault.read_trashed(&note).unwrap(), text);
    vault.delete_trashed(&note).unwrap();
    assert_eq!(vault.trash().unwrap(), []);
}

#[test]
fn comments_go_to_the_trash_with_their_note() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    let has = |relative: &str| fixture.folder.path().join(relative).exists();
    let sidecar = ".pitaya/comments/work/a.md.json";
    vault.create(&path("work/a.md"), "first").unwrap();
    fs::create_dir_all(fixture.folder.path().join(".pitaya/comments/work")).unwrap();
    fixture.write(sidecar, "first");

    let note = vault.delete(&path("work/a.md")).unwrap();
    assert!(!has(sidecar));
    vault.create(&path("work/a.md"), "second").unwrap();
    fixture.write(sidecar, "second");
    assert_eq!(vault.restore(&note).unwrap(), path("work/a 2.md"));
    assert_eq!(fixture.on_disk(sidecar), "second");
    let restored = ".pitaya/comments/work/a 2.md.json";
    assert_eq!(fixture.on_disk(restored), "first");

    let folder = vault.delete(&path("work")).unwrap();
    assert!(!has(".pitaya/comments/work"));
    fs::create_dir(fixture.folder.path().join(".pitaya/comments/work")).unwrap();
    fixture.write(sidecar, "left behind");
    vault.restore(&folder).unwrap();
    assert_eq!(fixture.on_disk(sidecar), "second");
    assert_eq!(fixture.on_disk(restored), "first");
    let left = vault.trash().unwrap();
    assert_eq!(left[0].path, path(".pitaya/comments/work"));

    let note = vault.delete(&path("work/a.md")).unwrap();
    vault.delete_trashed(&note).unwrap();
    vault.delete_trashed(&left[0].id).unwrap();
    let trash = fs::read_dir(fixture.folder.path().join(".pitaya/trash")).unwrap();
    assert_eq!(trash.count(), 0);
}

#[test]
fn duplicates_and_new_names_avoid_taken_paths() {
    let fixture = Fixture::with(|root| fs::write(root.join("a.md"), "text").unwrap());
    let vault = &fixture.vault;
    let name = FileName::parse("a.md").unwrap();
    let taken = VaultPath::root().join(&name);
    assert_eq!(
        vault.duplicate(&taken, |bytes| bytes).unwrap().path,
        path("a (copy).md")
    );
    assert_eq!(
        vault.duplicate(&taken, |bytes| bytes).unwrap().path,
        path("a (copy) 2.md")
    );
    assert_eq!(vault.snapshot().available_path(&taken), path("a 2.md"));
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Workspace {
    tabs: Vec<String>,
    counters: BTreeMap<String, u32>,
}

#[test]
fn state_files_keep_fields_they_do_not_know() {
    let fixture = Fixture::with(|root| {
        fs::create_dir(root.join(".pitaya")).unwrap();
        fs::write(
            root.join(".pitaya/workspace.json"),
            r#"{"zoom": 1.5, "tabs": ["a"], "newer": {"x": [1]}}"#,
        )
        .unwrap();
    });
    let state = StatePath::parse("workspace.json").unwrap();
    thread::scope(|scope| {
        for writer in 0..4 {
            let (vault, state) = (&fixture.vault, &state);
            scope.spawn(move || {
                for _ in 0..5 {
                    vault
                        .update_state(state, |workspace: &mut Workspace| {
                            *workspace.counters.entry(writer.to_string()).or_default() += 1;
                        })
                        .unwrap();
                }
            });
        }
    });
    let stored: serde_json::Value =
        serde_json::from_str(&fixture.on_disk(".pitaya/workspace.json")).unwrap();
    assert_eq!(
        stored,
        serde_json::json!({
            "zoom": 1.5,
            "tabs": ["a"],
            "newer": {"x": [1]},
            "counters": {"0": 5, "1": 5, "2": 5, "3": 5},
        })
    );
}

#[test]
fn a_damaged_state_file_is_reported_and_kept() {
    let fixture = Fixture::with(|root| {
        fs::create_dir(root.join(".pitaya")).unwrap();
        fs::write(root.join(".pitaya/app.json"), "{ \"half\":").unwrap();
    });
    let state = StatePath::parse("app.json").unwrap();
    let result = fixture
        .vault
        .update_state(&state, |workspace: &mut Workspace| {
            workspace.tabs.clear();
        });
    assert!(matches!(result, Err(Error::InvalidState { .. })));
    assert_eq!(fixture.on_disk(".pitaya/app.json"), "{ \"half\":");
}

#[test]
fn only_foreign_config_changes_are_reported() {
    let fixture = Fixture::new();
    let own = StatePath::parse("plugins/own/data.json").unwrap();
    fixture
        .vault
        .update_state(&own, |workspace: &mut Workspace| {
            workspace.tabs.push("x".into())
        })
        .unwrap();
    fs::write(fixture.folder.path().join(".pitaya/app.json"), "{}").unwrap();
    loop {
        if let VaultEvent::ConfigChanged(paths) = fixture.events.recv_timeout(PATIENCE).unwrap() {
            assert_eq!(paths, [path(".pitaya/app.json")]);
            break;
        }
    }
}

#[test]
fn a_vault_is_open_once_and_keeps_its_identity() {
    let folder = tempfile::tempdir().unwrap();
    let (vault, _events) = Vault::open(folder.path()).unwrap();
    let info = vault.info().unwrap();
    vault.set_name(Some(" Work ")).unwrap();
    assert!(matches!(
        Vault::open(folder.path()),
        Err(Error::AlreadyOpen(_))
    ));

    drop(vault);
    let (vault, _events) = Vault::open(folder.path()).unwrap();
    assert_eq!(vault.info().unwrap().id, info.id);
    assert_eq!(vault.info().unwrap().name.as_deref(), Some("Work"));

    drop(vault);
    fs::write(folder.path().join(".pitaya/vault.json"), "broken").unwrap();
    assert!(matches!(
        Vault::open(folder.path()),
        Err(Error::InvalidState { .. })
    ));
    assert_eq!(
        fs::read_to_string(folder.path().join(".pitaya/vault.json")).unwrap(),
        "broken"
    );
}

#[test]
fn drafts_are_replaced_listed_and_restored_as_new_notes() {
    let fixture = Fixture::with(|root| fs::write(root.join("note.md"), "on disk").unwrap());
    let vault = &fixture.vault;
    let note = VaultPath::parse("note.md").unwrap();

    let first = vault.keep_draft(&note, None, "one").unwrap();
    let second = vault.keep_draft(&note, Some(&first), "two").unwrap();
    assert_eq!(first, second);
    let other = vault.keep_draft(&note, None, "three").unwrap();
    assert_ne!(first, other);

    let items = vault.recovered().unwrap();
    let names: Vec<_> = items.iter().map(|item| item.name.as_deref()).collect();
    assert_eq!(names, [Some("note.md"), Some("note.md")]);
    assert_eq!(vault.read_recovered(&first).unwrap(), b"two");

    let restored = vault.restore_recovered(&first, &note).unwrap();
    assert_eq!(restored.path.as_str(), "note 2.md");
    assert_eq!(fixture.on_disk("note 2.md"), "two");
    assert_eq!(fixture.on_disk("note.md"), "on disk");

    vault.discard_recovered(&other).unwrap();
    vault.discard_recovered(&other).unwrap();
    assert_eq!(vault.recovered().unwrap(), []);
}

#[test]
fn a_file_is_recognized_after_another_program_renames_it() {
    let fixture = Fixture::with(|root| {
        fs::write(root.join("a.md"), "a").unwrap();
        fs::write(root.join("b.md"), "a").unwrap();
    });
    let stamp = |name: &str| {
        let snapshot = fixture.vault.snapshot();
        let entry = snapshot.entry(&VaultPath::parse(name).unwrap());
        *entry.unwrap().stamp().unwrap()
    };
    let (before, unrelated) = (stamp("a.md"), stamp("b.md"));
    let root = fixture.folder.path();
    fs::rename(root.join("a.md"), root.join("c.md")).unwrap();
    fixture.external_changes();
    assert!(before.is_same_file(&stamp("c.md")));
    assert!(!before.is_same_file(&unrelated));
}

#[test]
fn deletes_a_file_only_in_the_version_that_was_seen() {
    let Fixture {
        vault,
        folder: _folder,
        ..
    } = Fixture::new();
    let note = path("Note.md");
    let saved = vault.create(&note, "seen").unwrap();
    let edited = vault.edit(&note, saved.revision, "edited").unwrap();
    assert!(matches!(
        vault.delete_version(&note, saved.revision),
        Err(Error::Conflict { current, .. }) if current == edited.revision
    ));
    assert_eq!(&*vault.read(&note).unwrap().text, "edited");
    let id = vault.delete_version(&note, edited.revision).unwrap();
    assert_eq!(vault.trash().unwrap()[0].id, id);
}

#[test]
fn only_folders_with_nothing_in_them_go_with_their_last_file() {
    let fixture = Fixture::new();
    let vault = &fixture.vault;
    let note = path("a/b/c/note.md");
    vault.create(&note, "").unwrap();
    vault.create_folder(&path("a/mine")).unwrap();
    vault.remove_emptied_folders(&note).unwrap();
    assert!(vault.snapshot().contains(&note));

    vault.delete(&note).unwrap();
    fs::write(fixture.folder.path().join("a/b/.hidden"), "").unwrap();
    vault.remove_emptied_folders(&note).unwrap();
    assert!(!vault.snapshot().contains(&path("a/b/c")));
    assert!(fixture.folder.path().join("a/b/.hidden").exists());

    fs::remove_file(fixture.folder.path().join("a/b/.hidden")).unwrap();
    vault.remove_emptied_folders(&note).unwrap();
    assert_eq!(fixture.paths(), ["a", "a/mine"]);
}

#[test]
fn an_imported_folder_appears_complete_or_not_at_all() {
    let fixture = Fixture::with(|root| {
        fs::create_dir(root.join("Mine")).unwrap();
        fs::write(root.join("Mine/a.md"), "mine").unwrap();
    });
    let vault = &fixture.vault;
    let files = || {
        let snapshot = vault.snapshot();
        snapshot
            .entries()
            .filter(|entry| !entry.is_folder())
            .count()
    };
    let import = |to: &str, is_complete: bool| {
        vault.import_folder(&VaultPath::parse(to).unwrap(), |folder| {
            fs::create_dir(folder.join("Sub")).unwrap();
            fs::write(folder.join("Sub/a.md"), "theirs").unwrap();
            if is_complete {
                Ok(())
            } else {
                Err(Error::Closed)
            }
        })
    };
    assert!(matches!(import("New", false), Err(Error::Closed)));
    assert!(matches!(import("Mine", true), Err(Error::AlreadyExists(_))));
    assert_eq!(fixture.on_disk("Mine/a.md"), "mine");
    assert_eq!(files(), 1);

    import("New", true).unwrap();
    assert_eq!(fixture.on_disk("New/Sub/a.md"), "theirs");
    assert_eq!(files(), 2);
    assert!(!fixture.folder.path().join(".pitaya/cache/import").exists());
}
