use std::{fs, path::Path, time::Duration};

use pretty_assertions::assert_eq;
use tempfile::TempDir;

use super::{retention::expired, *};

struct Fixture {
    vault: Vault,
    folder: TempDir,
}

impl Fixture {
    fn new(notes: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (note, text) in notes {
            let location = folder.path().join(note);
            fs::create_dir_all(location.parent().unwrap()).unwrap();
            fs::write(location, text).unwrap();
        }
        let (vault, _) = Vault::open_unwatched(folder.path()).unwrap();
        Self { vault, folder }
    }

    fn history(&self) -> std::path::PathBuf {
        self.folder.path().join(".pitaya/history")
    }

    /// Writes `text` as sync and plugins do, which keeps every version.
    fn write(&self, note: &str, text: &str) {
        let base = self.vault.read(&path(note)).unwrap().revision;
        self.vault.edit(&path(note), base, text).unwrap();
    }

    fn save_typing(&self, note: &str, text: &str) {
        let base = self.vault.read(&path(note)).unwrap().revision;
        self.vault.save_typing(&path(note), base, text).unwrap();
    }

    /// The earlier texts of a note, the latest first.
    fn texts(&self, note: &str) -> Vec<String> {
        let versions = self.vault.versions(&path(note)).unwrap();
        let read = |version: &NoteVersion| self.vault.read_version(&path(note), &version.id);
        versions
            .iter()
            .map(|version| read(version).unwrap())
            .collect()
    }

    fn index(&self) -> serde_json::Value {
        serde_json::from_slice(&fs::read(self.history().join("index.json")).unwrap()).unwrap()
    }

    fn write_index(&self, notes: &serde_json::Value) {
        let index = serde_json::json!({"version": 1, "notes": notes});
        fs::write(self.history().join("index.json"), index.to_string()).unwrap();
    }
}

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

fn folders(history: &Path) -> usize {
    let entries = fs::read_dir(history).unwrap().flatten();
    entries.filter(|entry| entry.path().is_dir()).count()
}

#[test]
fn every_text_that_is_not_typed_is_kept() {
    let fixture = Fixture::new(&[("a.md", "one"), ("data.json", "1")]);
    fixture.write("a.md", "two");
    fixture.write("a.md", "three");
    fixture.write("data.json", "2");
    assert_eq!(fixture.texts("a.md"), ["two", "one"]);
    assert_eq!(fixture.texts("data.json"), [""; 0]);
}

#[test]
fn typing_keeps_one_text_in_five_minutes_without_asking_the_disk() {
    let fixture = Fixture::new(&[("a.md", "one")]);
    fixture.save_typing("a.md", "two");
    fixture.save_typing("a.md", "three");
    assert_eq!(fixture.texts("a.md"), ["one"]);

    fs::remove_dir_all(fixture.history()).unwrap();
    fixture.save_typing("a.md", "four");
    assert!(!fixture.history().exists());
}

#[test]
fn versions_follow_a_note_and_a_new_note_starts_its_own() {
    let fixture = Fixture::new(&[("work/a.md", "one")]);
    fixture.write("work/a.md", "two");
    fixture.vault.rename(&path("work"), &path("done")).unwrap();
    assert_eq!(fixture.texts("done/a.md"), ["one"]);

    fixture.vault.create(&path("work/a.md"), "new").unwrap();
    fixture.write("work/a.md", "newer");
    assert_eq!(fixture.texts("work/a.md"), ["new"]);
    assert_eq!(fixture.texts("done/a.md"), ["one"]);
}

#[test]
fn versions_come_back_with_a_note_and_go_for_good_with_it() {
    let fixture = Fixture::new(&[("a.md", "one")]);
    let vault = &fixture.vault;
    fixture.write("a.md", "two");
    let id = vault.delete(&path("a.md")).unwrap();
    assert_eq!(fixture.texts("a.md"), [""; 0]);
    vault.restore(&id).unwrap();
    assert_eq!(fixture.texts("a.md"), ["one"]);

    let id = vault.delete(&path("a.md")).unwrap();
    vault.create(&path("a.md"), "other").unwrap();
    fixture.write("a.md", "another");
    vault.delete_trashed(&id).unwrap();
    assert_eq!(fixture.texts("a.md"), ["other"]);
    assert_eq!(folders(&fixture.history()), 1);
}

#[test]
fn versions_of_a_note_that_the_old_app_deleted_go_for_good_too() {
    let fixture = Fixture::new(&[("work/a.md", "one")]);
    let vault = &fixture.vault;
    fixture.write("work/a.md", "two");
    let id = vault.delete(&path("work")).unwrap();
    let folder = HistoryId::first("work/a.md");
    fs::remove_file(fixture.history().join(folder.as_str()).join(NOTE_FILE)).unwrap();
    fixture.write_index(&serde_json::json!({}));
    vault.delete_trashed(&id).unwrap();
    assert_eq!(folders(&fixture.history()), 0);
}

#[test]
fn a_damaged_index_is_made_again_from_the_folders() {
    let fixture = Fixture::new(&[("a.md", "one"), ("b.md", "first")]);
    fixture.write("a.md", "two");
    fixture.write("b.md", "second");
    fixture.vault.rename(&path("b.md"), &path("c.md")).unwrap();
    fs::write(
        fixture.history().join("index.json"),
        "{\"version\": 1, \"no",
    )
    .unwrap();
    assert_eq!(fixture.texts("a.md"), ["one"]);
    assert_eq!(fixture.texts("c.md"), ["first"]);
}

#[test]
fn an_index_that_leads_out_of_the_history_moves_and_deletes_nothing_there() {
    let fixture = Fixture::new(&[("a.md", "one")]);
    fixture.write("a.md", "two");
    let outside = fixture.folder.path().join(".pitaya/somewhere");
    fs::create_dir(&outside).unwrap();
    let version = NoteVersion::new(
        UNIX_EPOCH,
        VersionReason::Edit,
        VersionHash("0".repeat(16)),
        0,
    );
    let theirs = outside.join(&version.id.0);
    fs::write(&theirs, "theirs").unwrap();
    fixture.write_index(&serde_json::json!({"b.md": "../somewhere"}));

    fixture.vault.rename(&path("a.md"), &path("b.md")).unwrap();
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
    assert_eq!(fixture.texts("b.md"), ["one"]);
}

#[test]
fn an_index_that_the_old_app_wrote_over_ours_loses_nothing() {
    let fixture = Fixture::new(&[("a.md", "one")]);
    fixture.write("a.md", "two");
    fixture.vault.rename(&path("a.md"), &path("b.md")).unwrap();
    let theirs = serde_json::json!({"a.md": HistoryId::first("a.md"), "their.md": "abc"});
    fixture.write_index(&theirs);
    fixture.write("b.md", "three");

    fixture.vault.tidy_history().unwrap();
    assert_eq!(fixture.texts("b.md"), ["two", "one"]);
    let notes = &fixture.index()["notes"];
    assert_eq!(notes["their.md"], "abc");
    assert_eq!(notes.as_object().unwrap().len(), 2);
}

#[test]
fn old_versions_go_and_the_last_of_each_day_stays() {
    let now = SystemTime::now();
    let hour = Duration::from_secs(60 * 60);
    let hash = VersionHash::parse(&"0".repeat(HASH_DIGITS)).unwrap();
    let version =
        |hours: u32| NoteVersion::new(now - hour * hours, VersionReason::Edit, hash.clone(), 1);
    let recent = [version(23), version(2), version(1)];
    assert_eq!(expired(&recent, now), []);
    let old = version(24 * 31);
    let same_time = [version(24 * 9), version(24 * 9)];
    let versions = [&[old.clone()][..], &same_time, &recent].concat();
    assert_eq!(expired(&versions, now), [same_time[0].clone(), old]);
}

#[test]
fn tidying_removes_what_is_empty_or_too_old() {
    let fixture = Fixture::new(&[("a.md", "one"), ("b.md", "first")]);
    fixture.write("a.md", "two");
    fixture.write("b.md", "second");
    let folder = fixture.history().join(HistoryId::first("a.md").as_str());
    let version = fixture.vault.versions(&path("a.md")).unwrap().remove(0);
    let old = version.id.0.replacen('1', "0", 1);
    fs::rename(folder.join(&version.id.0), folder.join(old)).unwrap();
    fixture.vault.tidy_history().unwrap();
    assert!(!folder.exists());
    assert_eq!(fixture.texts("b.md"), ["first"]);
    assert_eq!(fixture.index()["notes"].as_object().unwrap().len(), 1);
}
