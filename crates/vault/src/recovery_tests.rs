//! Tests that take the place of the operating system: a crash, and a watcher that lost events.

use std::{env, fs, path::Path, process::Command};

use pretty_assertions::assert_eq;
use tempfile::TempDir;

use crate::*;

const CRASHING_VAULT: &str = "PITAYA_TEST_CRASHING_VAULT";

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

fn open_unwatched(root: &Path) -> (Vault, Receiver<VaultEvent>) {
    Vault::open_unwatched(root).unwrap()
}

fn external_changes(events: &Receiver<VaultEvent>) -> Vec<String> {
    let mut found = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let VaultEvent::Changed {
            origin: Origin::External,
            changes,
            ..
        } = event
        {
            found.extend(changes.iter().map(|change| match change {
                Change::Added(entry) => format!("+{}", entry.path()),
                Change::Modified { entry, .. } => format!("~{}", entry.path()),
                Change::Removed(entry) => format!("-{}", entry.path()),
                Change::Renamed { from, to } => format!("{from}>{to}"),
            }));
        }
    }
    found.sort_unstable();
    found
}

fn vault_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("sub")).unwrap();
    fs::write(folder.path().join("note.md"), "old").unwrap();
    fs::write(folder.path().join("sub/inner.md"), "inner").unwrap();
    folder
}

#[test]
fn a_crash_between_staging_and_rename_leaves_the_note_intact() {
    if let Ok(root) = env::var(CRASHING_VAULT) {
        let (vault, _events) = open_unwatched(Path::new(&root));
        let location = vault.location().join("note.md");
        let _staged = vault.inner.staging.new_version(&location, b"new").unwrap();
        std::process::abort();
    }

    let folder = vault_folder();
    let staging = folder.path().join(".pitaya/cache/staging");
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "recovery_tests::a_crash_between_staging_and_rename_leaves_the_note_intact",
        ])
        .env(CRASHING_VAULT, folder.path())
        .output()
        .unwrap()
        .status;
    assert!(!status.success());
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 1);

    let (vault, _events) = open_unwatched(folder.path());
    let note = vault.read(&path("note.md")).unwrap();
    assert_eq!(&*note.text, "old");
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    vault.edit(&note.path, note.revision, "newer").unwrap();
    assert_eq!(&*vault.read(&note.path).unwrap().text, "newer");
}

#[test]
fn a_rescan_finds_what_the_operating_system_did_not_report() {
    let folder = vault_folder();
    let root = folder.path();
    let (vault, events) = open_unwatched(root);

    fs::write(root.join("note.md"), "changed").unwrap();
    fs::write(root.join("new.md"), "new").unwrap();
    fs::remove_dir_all(root.join("sub")).unwrap();
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/b/deep.md"), "deep").unwrap();
    vault.rescan().unwrap();

    assert_eq!(
        external_changes(&events),
        [
            "+a",
            "+a/b",
            "+a/b/deep.md",
            "+new.md",
            "-sub",
            "-sub/inner.md",
            "~note.md"
        ]
    );
    vault.rescan().unwrap();
    assert_eq!(external_changes(&events), [""; 0]);
}

#[test]
fn a_same_size_edit_right_after_an_own_write_is_noticed() {
    let folder = vault_folder();
    let (vault, events) = open_unwatched(folder.path());
    let saved = vault.create(&path("own.md"), "ours").unwrap();
    let location = folder.path().join("own.md");
    let modified = fs::metadata(&location).unwrap().modified().unwrap();
    fs::write(&location, "them").unwrap();
    fs::File::options()
        .write(true)
        .open(&location)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    vault
        .inner
        .reconcile(vec![saved.path.clone()], Origin::External);
    assert_eq!(external_changes(&events), ["~own.md"]);
    vault.inner.reconcile(vec![saved.path], Origin::External);
    assert_eq!(external_changes(&events), [""; 0]);
}

#[test]
fn own_content_written_again_by_another_program_is_not_a_change() {
    let folder = vault_folder();
    let (vault, events) = open_unwatched(folder.path());
    let saved = vault.create(&path("own.md"), "ours").unwrap();
    fs::remove_file(folder.path().join("own.md")).unwrap();
    fs::write(folder.path().join("own.md"), "ours").unwrap();
    vault.inner.reconcile(vec![saved.path], Origin::External);
    assert_eq!(external_changes(&events), [""; 0]);
}

#[test]
fn a_vanished_vault_folder_does_not_look_like_deleted_notes() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("vault");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("note.md"), "text").unwrap();
    let (vault, events) = open_unwatched(&root);

    fs::rename(&root, parent.path().join("moved")).unwrap();
    fs::create_dir(&root).unwrap();
    vault
        .inner
        .reconcile(vec![path("note.md")], Origin::External);
    assert!(vault.rescan().is_err());

    assert!(matches!(events.try_recv(), Ok(VaultEvent::RootLost)));
    assert!(vault.snapshot().contains(&path("note.md")));
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_keeps_its_notes_in_the_index() {
    use std::os::unix::fs::PermissionsExt;

    let folder = vault_folder();
    let (vault, events) = open_unwatched(folder.path());
    let sub = folder.path().join("sub");
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o000)).unwrap();
    vault.rescan().unwrap();
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(external_changes(&events), [""; 0]);
    assert!(vault.snapshot().contains(&path("sub/inner.md")));
}

#[test]
fn a_file_renamed_and_edited_at_once_keeps_its_new_spelling() {
    let folder = vault_folder();
    let (vault, events) = open_unwatched(folder.path());
    if vault.inner.case == path::CaseRule::Sensitive {
        return;
    }
    fs::rename(folder.path().join("note.md"), folder.path().join("NOTE.md")).unwrap();
    fs::write(folder.path().join("NOTE.md"), "edited").unwrap();
    vault
        .inner
        .reconcile(vec![path("NOTE.md"), path("note.md")], Origin::External);
    assert_eq!(
        vault.snapshot().entry(&path("note.md")).unwrap().name(),
        "NOTE.md"
    );
    assert!(external_changes(&events).contains(&"note.md>NOTE.md".to_owned()));
}

#[test]
fn a_large_batch_from_another_program_is_complete() {
    let folder = vault_folder();
    let (vault, events) = open_unwatched(folder.path());
    let names: Vec<_> = (0..1000).map(|index| format!("bulk {index}.md")).collect();
    for name in &names {
        fs::write(folder.path().join(name), name).unwrap();
    }
    vault.inner.reconcile(
        names.iter().map(|name| path(name)).collect(),
        Origin::External,
    );
    assert_eq!(external_changes(&events).len(), names.len());
    assert!(
        names
            .iter()
            .all(|name| vault.snapshot().contains(&path(name)))
    );
}

#[test]
fn a_moved_vault_is_not_made_again_where_it_was() {
    let parent = tempfile::tempdir().unwrap();
    let (root, moved) = (parent.path().join("vault"), parent.path().join("moved"));
    fs::create_dir(&root).unwrap();
    let (vault, _events) = open_unwatched(&root);
    let saved = vault.create(&path("note.md"), "text").unwrap();
    let draft = vault.keep_draft(&saved.path, None, "draft").unwrap();
    let settings = StatePath::parse("app.json").unwrap();
    fs::rename(&root, &moved).unwrap();

    let failures = || {
        [
            vault.edit(&saved.path, saved.revision, "more").err(),
            vault.create(&path("folder/new.md"), "new").err(),
            vault.create_folder(&path("folder")).err(),
            vault.read(&saved.path).err(),
            vault.delete(&saved.path).err(),
            vault.rename(&saved.path, &path("other.md")).err(),
            vault.keep_draft(&saved.path, Some(&draft), "more").err(),
            vault.keep_draft(&saved.path, None, "more").err(),
            vault.missing_folders(&[path("Work")]).err(),
            vault
                .update_state(&settings, |value: &mut serde_json::Value| {
                    *value = serde_json::json!({"a": 1});
                })
                .err(),
        ]
    };
    let is_lost = |error: &Option<Error>| matches!(error, Some(Error::RootLost(_)));
    assert!(failures().iter().all(is_lost));
    vault.tidy_history().ok();
    assert!(!root.exists());

    fs::create_dir(&root).unwrap();
    assert!(failures().iter().all(is_lost));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);

    fs::remove_dir(&root).unwrap();
    fs::rename(&moved, &root).unwrap();
    vault.edit(&saved.path, saved.revision, "more").unwrap();
}
