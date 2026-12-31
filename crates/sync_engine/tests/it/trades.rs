//! Restricted folders and notes that trade names with open ones.

use std::{collections::BTreeSet, fs};

use secrets::Password;
use sync::{AccessLevel, PathRule, Principal, RuleEntry, SyncPath};
use sync_client::VaultFiles;
use sync_engine::{ActivityKind, Phase};
use sync_test_server::Rules;
use vault::TrashedContent;

use crate::world::{Device, MEMBER, World, place, vault_id};

const COMMENTS: &str = ".pitaya/comments/";

pub fn world() -> World {
    let world = World::new();
    world.server.set_rules(Rules {
        refresh_rotates: false,
        history_follows_rename: true,
        rename_leaves_tombstone: true,
        ..Rules::default()
    });
    world
}

/// The files with the word "secret" that somebody gets from the server.
pub fn secrets_now(files: &VaultFiles) -> BTreeSet<String> {
    let list = files.list().unwrap().files.items.into_iter();
    list.filter(|file| {
        files
            .download(&file.path, None)
            .is_ok_and(|content| String::from_utf8_lossy(&content.bytes).contains("secret"))
    })
    .map(|file| file.path.to_string())
    .collect()
}

/// The same with every version, also of deleted files.
pub fn secrets(files: &VaultFiles) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let list = files.list_with_deleted().unwrap().files;
    for file in list.items {
        let mut versions = vec![None];
        versions.extend(
            files
                .history(&file.path)
                .unwrap_or_default()
                .iter()
                .map(|version| Some(version.version)),
        );
        for version in versions {
            if let Ok(content) = files.download(&file.path, version)
                && String::from_utf8_lossy(&content.bytes).contains("secret")
            {
                found.insert(format!("{} {version:?}", file.path));
            }
        }
    }
    found
}

pub fn write(device: &Device, path: &str, text: &str) {
    device.write(path, text);
    let comments = device.root().join(format!("{COMMENTS}{path}.json"));
    fs::create_dir_all(comments.parent().unwrap()).unwrap();
    let content = format!(r#"{{"version":1,"threads":{{}},"x":"{text}"}}"#);
    fs::write(comments, content.replace('\n', " ")).unwrap();
}

pub fn relocate(device: &Device, from: &str, to: &str) {
    device.rename(from, to);
    comments::relocate(device.vault(), &place(from), &place(to)).unwrap();
}

/// Like `mv` in a terminal, while the app does not run.
fn relocate_closed(device: &Device, from: &str, to: &str) {
    for base in ["", COMMENTS] {
        let root = device.root().join(base);
        fs::rename(root.join(from), root.join(to)).unwrap();
    }
}

fn trade(device: &mut Device, one: &str, other: &str, is_closed: bool) {
    let steps = [(one, "between"), (other, one), ("between", other)];
    if is_closed {
        device.close();
        for (from, to) in steps {
            relocate_closed(device, from, to);
        }
        device.reopen();
    } else {
        for (from, to) in steps {
            relocate(device, from, to);
        }
    }
}

/// An owner and an editor. `closed/` is restricted to `entries`, and both folders have some history.
fn shared(world: &World, names: [&str; 2], is_member_in: bool) -> [Device; 2] {
    let mut devices = [world.device(0), world.device(3)];
    let overview = devices[0].client.overview(&vault_id()).unwrap();
    let mut members = overview.members.items.into_iter();
    let member = members.find(|member| member.email == MEMBER).unwrap();
    let entries: Vec<_> = is_member_in
        .then_some(RuleEntry {
            principal: Principal::User(member.user_id),
            level: AccessLevel::Edit,
        })
        .into_iter()
        .collect();
    let restrict = |rule: &mut PathRule| {
        rule.restricted = true;
        rule.entries.clone_from(&entries);
    };
    let client = &devices[0].client;
    client
        .change_path_rule(&vault_id(), "closed/", restrict)
        .unwrap();
    for text in ["first", "second"] {
        write(
            &devices[0],
            &format!("closed/{}", names[0]),
            &format!("secret {text}\n"),
        );
        write(
            &devices[0],
            &format!("open/{}", names[1]),
            &format!("public {text} words\n"),
        );
        devices[0].restart();
        world.settle(&mut devices);
    }
    devices
}

pub fn learn_access(world: &World, devices: &mut [Device]) {
    world.wait(11 * 60);
    world.settle(devices);
}

/// Another member, who may open neither the closed folder nor what comes from it.
fn outsider(world: &World, owner: &Device) -> VaultFiles {
    let client = world.stranger();
    let password = Password::new("another long password 7".to_owned());
    client
        .register("eve@example.org", &password, "Eve")
        .unwrap();
    let vault = vault_id();
    let (invite, _) = world.server.invite(&vault, "eve@example.org", "editor", "");
    client.accept_invite(&invite).unwrap();
    for pending in owner.client.pending_vault_keys(&vault).unwrap().items {
        let key = pending.public_key.unwrap();
        let owner = &owner.client;
        owner
            .grant_vault_key(&vault, &owner_key(owner), &pending.user_id, &key)
            .unwrap();
    }
    VaultFiles::new(client, vault, owner.key.clone())
}

fn owner_key(owner: &sync_client::Client) -> sync::VaultKey {
    let sync_client::VaultKeyAccess::Open(key) = owner.vault_key(&vault_id()).unwrap() else {
        panic!("the owner has the key");
    };
    key
}

fn settle_and_watch(world: &World, devices: &mut [Device], reader: &VaultFiles) {
    for _ in 0..40 {
        for device in &mut *devices {
            device.tick();
            assert_eq!(secrets(reader), BTreeSet::new());
        }
        world.wait(5);
    }
    world.settle(devices);
    learn_access(world, devices);
    assert_eq!(secrets(reader), BTreeSet::new());
}

fn is_restricted(world: &World, path: &str) -> bool {
    let rules = world.server.path_rules(&vault_id());
    rules
        .iter()
        .any(|rule| rule.path == path && rule.restricted)
}

#[test]
fn folders_that_an_owner_trades_stay_closed() {
    for names in [["pay.md", "pay.md"], ["pay.md", "plan.md"]] {
        for is_closed in [false, true] {
            let world = world();
            let mut devices = shared(&world, names, false);
            let member = devices[1].files();
            assert_eq!(secrets(&member), BTreeSet::new());
            trade(&mut devices[0], "closed", "open", is_closed);
            settle_and_watch(&world, &mut devices, &member);
            for path in ["closed/", "open/", ".pitaya/comments/open/"] {
                assert!(is_restricted(&world, path), "{path} {names:?} {is_closed}");
            }
            let closed = devices[0].engine().status().closed;
            let reopen: Vec<_> = closed.iter().map(|closed| closed.reopen.clone()).collect();
            assert_eq!(reopen, [Some(PathRule::none("closed/"))], "{names:?}");
            let there = devices[0].remote_tree();
            assert_eq!(there[&format!("open/{}", names[0])], "secret second\n");
            assert_eq!(
                there[&format!("closed/{}", names[1])],
                "public second words\n"
            );
            assert!(devices[1].tree().is_empty());

            let client = &devices[0].client;
            let reopen = |rule: &mut PathRule| *rule = PathRule::none("closed/");
            client
                .change_path_rule(&vault_id(), "closed/", reopen)
                .unwrap();
            learn_access(&world, &mut devices);
            assert_eq!(secrets(&member), BTreeSet::new(), "{names:?} {is_closed}");
            assert_eq!(
                devices[1].text(&format!("closed/{}", names[1])),
                "public second words\n"
            );
        }
    }
}

#[test]
fn an_owner_hears_which_folder_can_be_opened_again() {
    let world = world();
    let mut devices = shared(&world, ["pay.md", "pay.md"], false);
    trade(&mut devices[0], "closed", "open", false);
    let mut closed = Vec::new();
    for _ in 0..40 {
        world.wait(1);
        devices[0].tick();
        let status = devices[0].engine().status();
        closed = status.closed;
        if status.phase == Phase::UpToDate && !closed.is_empty() {
            break;
        }
    }
    let comments = format!("{COMMENTS}closed/pay.md.json").parse().unwrap();
    let there = devices[0].files().download(&comments, None).unwrap();
    let there = String::from_utf8_lossy(&there.bytes).into_owned();
    assert!(
        there.contains("public"),
        "comments follow before the owner hears: {there}"
    );
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0].path, "open/");
    assert_eq!(closed[0].reopen, Some(PathRule::none("closed/")));
}

#[test]
fn an_owner_hears_of_the_restriction_that_an_old_name_left() {
    let world = world();
    let mut devices = shared(&world, ["pay.md", "pay.md"], false);
    let member = devices[1].files();
    for (from, to) in [
        ("closed", "between"),
        ("open", "closed"),
        ("between", "open"),
    ] {
        relocate(&devices[0], from, to);
        settle_and_watch(&world, &mut devices, &member);
    }
    let closed = devices[0].engine().status().closed;
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0].path, "closed/");
    assert_eq!(closed[0].reopen, Some(PathRule::none("closed/")));
}

#[test]
fn folders_that_an_editor_trades_wait_for_someone_who_manages_the_vault() {
    for names in [["pay.md", "pay.md"], ["pay.md", "plan.md"]] {
        for is_closed in [false, true] {
            for undoes in [false, true] {
                let world = world();
                let mut devices = shared(&world, names, true);
                let reader = outsider(&world, &devices[0]);
                trade(&mut devices[1], "closed", "open", is_closed);
                settle_and_watch(&world, &mut devices, &reader);
                let is_same = names[0] == names[1];
                assert_eq!(devices[1].engine().status().held.is_empty(), !is_same);
                if is_same && undoes {
                    trade(&mut devices[1], "closed", "open", is_closed);
                    settle_and_watch(&world, &mut devices, &reader);
                    assert!(devices[1].engine().status().held.is_empty());
                    assert_eq!(devices[0].remote_tree()["closed/pay.md"], "secret second\n");
                    assert_eq!(
                        devices[0].remote_tree()["open/pay.md"],
                        "public second words\n"
                    );
                    continue;
                }
                let rules = world.server.path_rules(&vault_id());
                let known = rules.into_iter().find(|rule| rule.path == "closed/");
                let entries = known.unwrap().entries;
                let restrict = |rule: &mut PathRule| {
                    rule.restricted = true;
                    rule.entries = entries;
                };
                let client = &devices[0].client;
                client
                    .change_path_rule(&vault_id(), "open/", restrict)
                    .unwrap();
                settle_and_watch(&world, &mut devices, &reader);
                world.wait(25 * 60 * 60);
                settle_and_watch(&world, &mut devices, &reader);
                let there = devices[0].remote_tree();
                assert_eq!(there[&format!("open/{}", names[0])], "secret second\n");
                assert_eq!(devices[0].tree(), devices[1].tree());
                assert!(devices[1].engine().status().waiting.is_empty());
            }
        }
    }
}

#[test]
fn a_crash_at_any_step_of_a_trade_opens_nothing() {
    for is_closed in [false, true] {
        for steps in (1..120).step_by(3) {
            let world = world();
            let mut devices = shared(&world, ["pay.md", "pay.md"], false);
            let member = devices[1].files();
            trade(&mut devices[0], "closed", "open", is_closed);
            devices[0].fuse.light(steps);
            for _ in 0..12 {
                devices[0].tick();
                assert_eq!(secrets(&member), BTreeSet::new(), "after {steps} steps");
                world.wait(2);
            }
            devices[0].restart();
            world.settle(&mut devices);
            learn_access(&world, &mut devices);
            assert_eq!(secrets(&member), BTreeSet::new(), "after {steps} steps");
            let there = devices[0].remote_tree();
            assert_eq!(there["open/pay.md"], "secret second\n", "{steps}");
            assert_eq!(there["closed/pay.md"], "public second words\n", "{steps}");
            assert!(
                there.keys().all(|path| !path.contains(".moving")),
                "{steps}"
            );
        }
    }
}

#[test]
fn two_computers_that_trade_the_same_folders_do_it_once() {
    for is_closed in [false, true] {
        let world = world();
        let mut devices = shared(&world, ["pay.md", "pay.md"], false);
        let member = devices[1].files();
        let mut owners = [devices[0].number, 1].map(|number| world.device(number));
        world.settle(&mut owners);
        for owner in &mut owners {
            trade(owner, "closed", "open", is_closed);
        }
        settle_and_watch(&world, &mut owners, &member);
        world.settle(&mut devices);
        for owner in &owners {
            assert_eq!(owner.text("open/pay.md"), "secret second\n");
            assert_eq!(owner.text("closed/pay.md"), "public second words\n");
            assert_eq!(owner.remote_tree()["open/pay.md"], "secret second\n");
        }
    }
}

#[test]
fn two_notes_that_trade_places_leave_the_folder_open() {
    let world = world();
    let mut devices = shared(&world, ["pay.md", "plan.md"], false);
    for number in 0..4 {
        write(&devices[0], &format!("open/{number}.md"), "for everyone\n");
    }
    world.settle(&mut devices);
    let member = devices[1].files();
    trade(&mut devices[0], "closed/pay.md", "open/plan.md", false);
    settle_and_watch(&world, &mut devices, &member);
    assert!(!is_restricted(&world, "open/"));
    assert!(is_restricted(&world, "open/plan.md"));
    assert_eq!(devices[0].remote_tree()["open/plan.md"], "secret second\n");
    assert_eq!(devices[1].text("open/0.md"), "for everyone\n");
    let log = devices[0].engine().activities(100).unwrap();
    assert!(
        log.iter()
            .any(|entry| entry.kind == ActivityKind::ClosedTrade)
    );
    let gone: SyncPath = "closed/pay.md".parse().unwrap();
    assert!(member.info(&gone).is_err());
}

#[test]
fn a_restricted_folder_renamed_while_the_app_is_closed_stays_closed() {
    for who in [0, 1] {
        let world = world();
        let mut devices = shared(&world, ["note.md", "other.md"], true);
        write(&devices[0], "closed/sub/deep.md", "secret deep\n");
        devices[0].restart();
        world.settle(&mut devices);
        let reader = outsider(&world, &devices[0]);
        learn_access(&world, &mut devices);

        devices[who].close();
        relocate_closed(&devices[who], "closed", "moved");
        for (note, text) in [("note.md", "secret third\n"), ("new.md", "secret new\n")] {
            fs::write(devices[who].root().join("moved").join(note), text).unwrap();
        }
        devices[who].reopen();
        settle_and_watch(&world, &mut devices, &reader);
        assert!(is_restricted(&world, "moved/"));
        for note in ["note.md", "new.md", "sub/deep.md"] {
            let path = format!("moved/{note}");
            assert_eq!(devices[1 - who].text(&path), devices[who].text(&path));
        }
    }
}

/// The files that [`with_restricted_note`] restricts, one by itself and one with its folder.
pub const RESTRICTED_FILES: [&str; 2] = ["own.md", "closed/note.md"];

/// A note that is restricted itself, for both members, and somebody who may not read it.
pub fn with_restricted_note(world: &World) -> ([Device; 2], VaultFiles) {
    let mut devices = shared(world, ["note.md", "other.md"], true);
    write(&devices[0], "own.md", "public words\n");
    devices[0].restart();
    world.settle(&mut devices);
    let rules = world.server.path_rules(&vault_id());
    let rule = rules.iter().find(|rule| rule.path == "closed/").unwrap();
    let restrict = |own: &mut PathRule| {
        own.restricted = true;
        own.entries.clone_from(&rule.entries);
    };
    let client = devices[0].client.clone();
    client
        .change_path_rule(&vault_id(), "own.md", restrict)
        .unwrap();
    let reader = outsider(world, &devices[0]);
    learn_access(world, &mut devices);
    (devices, reader)
}

#[test]
fn a_restricted_note_that_moved_and_changed_while_the_app_was_closed_stays_restricted() {
    for who in [0, 1] {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        devices[who].close();
        let root = devices[who].root().to_owned();
        fs::rename(root.join("own.md"), root.join("open/own.md")).unwrap();
        fs::write(root.join("open/own.md"), "a secret instead\n").unwrap();
        devices[who].reopen();
        settle_and_watch(&world, &mut devices, &reader);
        assert!(is_restricted(&world, "open/own.md"));
        assert_eq!(devices[1 - who].text("open/own.md"), "a secret instead\n");
        assert!(!devices[1 - who].tree().contains_key("own.md"));
    }
}

pub const OPEN: &str = "Another\n\nopen note\n";
pub const RESTRICTED: &str = "public words\n\nand a secret\n";

#[derive(Clone, Copy)]
enum Change {
    Renames(&'static str, &'static str),
    WritesOpenNote(&'static str),
    Deletes(&'static str),
}

use Change::{Deletes, Renames, WritesOpenNote};

/// The second device wrote in the restricted `own.md` while it was away, and the first one made
/// `changes`. The app stops `steps` after it hears of them.
fn stop_on_return(world: &World, changes: &[Change], steps: i64) -> ([Device; 2], VaultFiles) {
    let (mut devices, reader) = with_restricted_note(world);
    let away = devices[1].client.device_id().unwrap();
    world.server.set_offline(away.as_str(), true);
    write(&devices[1], "own.md", RESTRICTED);
    devices[1].tick();
    for change in changes {
        match change {
            Renames(from, to) => relocate(&devices[0], from, to),
            WritesOpenNote(path) => write(&devices[0], path, OPEN),
            Deletes(path) => devices[0].delete(path),
        }
        world.settle(&mut devices[..1]);
    }
    world.server.set_offline(away.as_str(), false);
    devices[1].fuse.light(steps);
    devices[1].tick();
    devices[1].tick();
    devices[1].fuse.light(0);
    (devices, reader)
}

/// Checks that the text stays in `restricted`, wherever the app stops.
fn assert_text_stays(changes: &[Change], restricted: &str, open: &str) {
    for steps in (0..40).step_by(3) {
        let world = world();
        let (mut devices, reader) = stop_on_return(&world, changes, steps);
        assert!(is_restricted(&world, restricted) && !is_restricted(&world, open));
        settle_and_watch(&world, &mut devices, &reader);
        for device in &devices {
            assert_eq!(device.text(open), OPEN, "after {steps} steps");
            assert_eq!(device.text(restricted), RESTRICTED, "after {steps} steps");
        }
    }
}

#[test]
fn text_of_a_restricted_note_stays_out_of_the_open_one_that_got_its_name() {
    let new = WritesOpenNote("own.md");
    for kept in ["kept.md", "open/own.md"] {
        assert_text_stays(&[Renames("own.md", kept), new], kept, "own.md");
    }
    let first = Renames("own.md", "between.md");
    let second = Renames("between.md", "kept.md");
    assert_text_stays(&[first, second, new], "kept.md", "own.md");
    assert_text_stays(&[first, new, second], "kept.md", "own.md");
    assert_text_stays(&[first, new, Deletes("between.md")], "between.md", "own.md");
}

#[test]
fn text_of_a_restricted_note_that_got_its_name_back_stays_out_of_the_open_one() {
    let changes = [
        Renames("own.md", "between.md"),
        WritesOpenNote("own.md"),
        Renames("own.md", "open.md"),
        Renames("between.md", "own.md"),
    ];
    assert_text_stays(&changes, "own.md", "open.md");
}

#[test]
fn text_of_a_restricted_note_stays_out_of_the_open_one_after_the_access_is_gone() {
    let changes = [Renames("own.md", "kept.md"), WritesOpenNote("own.md")];
    for steps in (0..40).step_by(3) {
        let world = world();
        let (mut devices, reader) = stop_on_return(&world, &changes, steps);
        devices[1].close();
        let client = devices[0].client.clone();
        client
            .change_path_rule(&vault_id(), "kept.md", |rule| rule.entries.clear())
            .unwrap();
        devices[1].reopen();
        settle_and_watch(&world, &mut devices, &reader);
        let tree = devices[1].tree();
        assert_eq!(tree["own.md"], OPEN, "after {steps} steps");
        assert!(!tree.contains_key("kept.md"), "after {steps} steps");
        let vault = devices[1].vault();
        let is_in_trash = vault.trash().unwrap().iter().any(|item| {
            matches!(vault.read_trashed(&item.id).unwrap(),
                TrashedContent::File(bytes) if String::from_utf8_lossy(&bytes).contains("secret"))
        });
        assert!(is_in_trash, "after {steps} steps");
    }
}

#[test]
fn files_that_can_be_a_restricted_note_wait_until_only_one_is_left() {
    for who in [0, 1] {
        let world = world();
        let (mut devices, reader) = with_restricted_note(&world);
        devices[who].close();
        let root = devices[who].root().to_owned();
        fs::remove_file(root.join("own.md")).unwrap();
        for (path, text) in [
            ("open/own.md", "a secret instead\n"),
            ("new/own.md", "another secret\n"),
            (".pitaya/comments/new/own.md.json", r#"{"x":"secret"}"#),
        ] {
            fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            fs::write(root.join(path), text).unwrap();
        }
        fs::write(root.join("new/free.md"), "free\n").unwrap();
        devices[who].reopen();
        settle_and_watch(&world, &mut devices, &reader);
        let status = devices[who].engine().status();
        let waiting: BTreeSet<_> = status.waiting.iter().map(|file| &*file.path).collect();
        for path in ["own.md", "open/own.md", "new/own.md"] {
            assert!(waiting.contains(path), "{path} in {waiting:?}");
        }
        assert_eq!(devices[1 - who].text("new/free.md"), "free\n");
        assert!(devices[1 - who].tree().contains_key("own.md"));

        devices[who].rename("new/own.md", "new/other.md");
        world.settle(&mut devices);
        learn_access(&world, &mut devices);
        assert!(is_restricted(&world, "open/own.md"));
        assert_eq!(devices[1 - who].text("open/own.md"), "a secret instead\n");
        assert_eq!(devices[1 - who].text("new/other.md"), "another secret\n");
        assert!(!devices[1 - who].tree().contains_key("own.md"));
        let secrets = secrets(&reader);
        assert!(secrets.iter().all(|path| path.contains("new/")));
    }
}
