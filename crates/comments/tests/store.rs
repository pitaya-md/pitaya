#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::fs;

use comments::{Anchor, Comments, Error, Message, change, read, relocate};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Vault, VaultPath};

const NOTE: &str = "Work/Plan.md";
const SIDECAR: &str = ".pitaya/comments/Work/Plan.md.json";

struct Folder {
    folder: TempDir,
    vault: Vault,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let location = folder.path().join(path);
            fs::create_dir_all(location.parent().unwrap()).unwrap();
            fs::write(location, text).unwrap();
        }
        let (vault, _) = Vault::open_unwatched(folder.path()).unwrap();
        Self { folder, vault }
    }

    fn text(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }

    fn json(&self, path: &str) -> Value {
        serde_json::from_str(&self.text(path).unwrap()).unwrap()
    }
}

fn path(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

/// As the TypeScript apps write it, with what a later version may add.
fn written() -> Value {
    json!({
        "version": 1,
        "threads": {
            "t1": {
                "id": "t1",
                "anchor": {"quote": "milk", "prefix": "Buy ", "suffix": "", "from": 4, "to": 8},
                "createdAt": 10,
                "createdBy": "u1",
                "resolvedAt": null,
                "resolvedBy": null,
                "messages": {
                    "m1": {
                        "id": "m1", "authorId": "u1", "body": "Oat?", "mentions": [],
                        "createdAt": 10, "editedAt": null, "deletedAt": null, "later": true
                    }
                }
            },
            "odd": {"anchor": "a later kind", "messages": {}}
        }
    })
}

fn say(body: &str) -> Message {
    Message::new("u2", body, Vec::new(), 20)
}

#[test]
fn a_change_keeps_what_this_version_does_not_know() {
    let folder = Folder::new(&[(SIDECAR, &written().to_string())]);
    let reply = say("Yes");
    let (is_there, comments) = change(&folder.vault, &path(NOTE), |comments| {
        comments.resolve("t1", "u1", 15);
        comments.reply("t1", reply.clone())
    })
    .unwrap();
    assert!(is_there);
    assert_eq!(comments.threads.len(), 1);

    let mut expected = written();
    expected["threads"]["t1"]["messages"][&reply.id] = json!({
        "id": reply.id, "authorId": "u2", "body": "Yes", "mentions": [],
        "createdAt": 20, "editedAt": null, "deletedAt": null
    });
    assert_eq!(folder.json(SIDECAR), expected);
}

#[test]
fn only_the_author_changes_a_message() {
    let mut comments: Comments = serde_json::from_value(written()).unwrap();
    assert!(!comments.edit("t1", "m1", "u2", "Mine", Vec::new(), 30));
    comments.delete("t1", "m1", "u2", 30);
    assert_eq!(comments.threads["t1"].messages()[0].body, "Oat?");

    comments.reply("t1", say("Yes"));
    comments.delete("t1", "m1", "u1", 30);
    assert!(comments.threads["t1"].message("m1").unwrap().is_deleted());
    let reply = comments.threads["t1"].messages()[1].id.clone();
    comments.delete("t1", &reply, "u2", 30);
    assert!(comments.threads.is_empty());
}

#[test]
fn files_that_cannot_be_read_stay_as_they_are() {
    for text in ["{ not json", r#"{"version":2,"threads":{}}"#] {
        let folder = Folder::new(&[(SIDECAR, text)]);
        assert!(read(&folder.vault, &path(NOTE)).is_err());
        let changed = change(&folder.vault, &path(NOTE), |comments| {
            comments.add_thread(Anchor::of("milk", 0..4), say("Hi"));
        });
        assert!(matches!(changed, Err(Error::Vault(_) | Error::Newer(_))));
        assert_eq!(folder.text(SIDECAR).as_deref(), Some(text));
    }
}

#[test]
fn half_an_emoji_in_the_context_does_not_hide_the_comments() {
    let text = written().to_string().replace("Buy ", r"\ude00 Buy ");
    let folder = Folder::new(&[(SIDECAR, &text)]);
    let comments = read(&folder.vault, &path(NOTE)).unwrap();
    assert_eq!(comments.threads["t1"].anchor.prefix, "\u{fffd} Buy ");
}

#[test]
fn comments_follow_a_renamed_folder_and_merge() {
    let mut there = written();
    there["threads"] = json!({
        "t1": written()["threads"]["t1"], "t2": written()["threads"]["t1"]
    });
    let mut moved = written();
    moved["later"] = json!("kept");
    let thread = &mut moved["threads"]["t1"];
    thread["pinned"] = json!(true);
    thread["resolvedAt"] = json!(40);
    thread["resolvedBy"] = json!("u2");
    thread["messages"]["m1"]["body"] = json!("Soy?");
    thread["messages"]["m1"]["editedAt"] = json!(30);
    let folder = Folder::new(&[
        (SIDECAR, &moved.to_string()),
        (
            ".pitaya/comments/Work/Deep/Other.md.json",
            &written().to_string(),
        ),
        (".pitaya/comments/Home/Plan.md.json", &there.to_string()),
        (".pitaya/comments/Workshop.md.json", "{}"),
    ]);
    relocate(&folder.vault, &path("Work"), &path("Home")).unwrap();

    let merged = folder.json(".pitaya/comments/Home/Plan.md.json");
    assert_eq!(merged["later"], moved["later"]);
    assert_eq!(merged["threads"]["t1"], moved["threads"]["t1"]);
    assert_eq!(merged["threads"]["t2"], there["threads"]["t2"]);
    let deep = folder.json(".pitaya/comments/Home/Deep/Other.md.json");
    assert_eq!(deep, written());
    assert_eq!(folder.text(SIDECAR), None);
    assert!(folder.text(".pitaya/comments/Workshop.md.json").is_some());

    relocate(&folder.vault, &path("Home/Plan.md"), &path("Home/plan.md")).unwrap();
    assert_eq!(folder.json(".pitaya/comments/Home/plan.md.json"), merged);

    relocate(&folder.vault, &path("Home"), &path("home")).unwrap();
    assert_eq!(folder.json(".pitaya/comments/home/plan.md.json"), merged);
    let names = fs::read_dir(folder.folder.path().join(".pitaya/comments")).unwrap();
    let mut names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["Work", "Workshop.md.json", "home"]);
}
