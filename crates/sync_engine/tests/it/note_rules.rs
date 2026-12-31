//! Who can read the earlier versions of a deleted note that had a restriction of its own.

use std::fs;

use sync::{AccessLevel, PathRule, Principal, RuleEntry};
use sync_engine::ActivityKind;

use crate::world::{Device, MEMBER, World, vault_id};

const PAY: &str = "pay.md";

fn rule_of(world: &World, path: &str) -> Option<PathRule> {
    let rules = world.server.path_rules(&vault_id());
    rules.into_iter().find(|rule| rule.path == path)
}

/// Two computers of the owner and one of an editor, who may write in the restricted note.
fn shared(world: &World) -> [Device; 3] {
    let mut devices = [world.device(0), world.device(1), world.device(3)];
    devices[0].write(PAY, "secret\n");
    devices[0].write("open.md", "open\n");
    world.settle(&mut devices);
    let overview = devices[0].client.overview(&vault_id()).unwrap();
    let mut members = overview.members.items.into_iter();
    let member = members.find(|member| member.email == MEMBER).unwrap();
    let change = |rule: &mut PathRule| {
        rule.restricted = true;
        rule.entries = vec![RuleEntry {
            principal: Principal::User(member.user_id.clone()),
            level: AccessLevel::Edit,
        }];
    };
    let client = &devices[0].client;
    client.change_path_rule(&vault_id(), PAY, change).unwrap();
    learn_access(world, &mut devices);
    devices
}

fn learn_access(world: &World, devices: &mut [Device]) {
    world.wait(11 * 60);
    world.settle(devices);
}

fn closed(device: &mut Device) -> usize {
    let log = device.engine().activities(100).unwrap();
    log.iter()
        .filter(|entry| entry.kind == ActivityKind::Closed)
        .count()
}

#[test]
fn a_deleted_note_keeps_its_restriction() {
    for deletes in [0, 2] {
        let world = World::new();
        let mut devices = shared(&world);
        let rule = rule_of(&world, PAY).unwrap();
        devices[deletes].delete(PAY);
        world.settle(&mut devices);
        assert_eq!(rule_of(&world, PAY), Some(rule));
        assert_eq!(closed(&mut devices[0]) + closed(&mut devices[1]), 1);
        assert!(!devices[0].remote_tree().contains_key(PAY));

        let open = |rule: &mut PathRule| {
            rule.restricted = false;
            rule.entries.clear();
        };
        let client = &devices[0].client;
        client.change_path_rule(&vault_id(), PAY, open).unwrap();
        learn_access(&world, &mut devices);
        devices[1].restart();
        learn_access(&world, &mut devices);
        assert_eq!(rule_of(&world, PAY), None, "it was removed on purpose");
    }
}

#[test]
fn a_manager_who_just_opened_the_vault_closes_the_versions_once() {
    let world = World::new();
    let mut devices = shared(&world);
    let rule = rule_of(&world, PAY).unwrap();
    let mut late = [world.device(2)];
    world.settle(&mut late);
    devices[2].delete(PAY);
    world.settle(&mut devices[2..]);
    world.settle(&mut late);
    assert_eq!(rule_of(&world, PAY), Some(rule));

    world.settle(&mut devices);
    let open = |rule: &mut PathRule| *rule = PathRule::none(PAY);
    let client = &devices[0].client;
    client.change_path_rule(&vault_id(), PAY, open).unwrap();
    learn_access(&world, &mut devices);
    learn_access(&world, &mut late);
    assert_eq!(rule_of(&world, PAY), None);
}

#[test]
fn a_restriction_that_goes_with_a_note_stays_away_from_the_old_path() {
    let world = World::new();
    let mut devices = shared(&world);
    devices[2].rename(PAY, "wages.md");
    world.settle(&mut devices);
    learn_access(&world, &mut devices);
    assert!(rule_of(&world, "wages.md").is_some());
    assert_eq!(rule_of(&world, PAY), None);

    let open = |rule: &mut PathRule| {
        rule.restricted = false;
        rule.entries.clear();
    };
    let client = &devices[0].client;
    client
        .change_path_rule(&vault_id(), "wages.md", open)
        .unwrap();
    learn_access(&world, &mut devices);
    assert_eq!(rule_of(&world, "wages.md"), None);
    assert_eq!(closed(&mut devices[0]) + closed(&mut devices[1]), 0);
}

#[test]
fn a_new_note_in_the_place_of_the_deleted_one_is_left_alone() {
    let world = World::new();
    let mut devices = shared(&world);
    devices[2].delete(PAY);
    world.settle(&mut devices[2..]);
    devices[2].write(PAY, "another note\n");
    world.settle(&mut devices[2..]);
    world.settle(&mut devices);
    learn_access(&world, &mut devices);
    assert_eq!(rule_of(&world, PAY), None);
    let log = devices[0].engine().activities(100).unwrap();
    assert!(log.iter().any(|entry| entry.kind == ActivityKind::LeftOpen));
}

#[test]
fn a_crash_at_any_step_of_the_deletion_leaves_the_versions_closed() {
    for steps in 1..60 {
        let world = World::new();
        let mut devices = shared(&world);
        let rule = rule_of(&world, PAY).unwrap();
        devices[0].delete(PAY);
        devices[0].fuse.light(steps);
        devices[0].tick();
        devices[0].restart();
        world.settle(&mut devices[..1]);
        learn_access(&world, &mut devices[..1]);
        assert!(!devices[0].remote_tree().contains_key(PAY));
        assert_eq!(rule_of(&world, PAY), Some(rule), "after {steps} steps");
    }
}

fn comments(note: &str) -> String {
    format!(".pitaya/comments/{note}.json")
}

/// A restricted note without comments gets another name, and somebody comments on it. `is_folder`
/// tells whether the restriction is the one of its folder.
fn comment_after_rename(world: &World, who: usize, is_folder: bool) -> ([Device; 3], String) {
    let mut devices = shared(world);
    let (from, to, note) = match is_folder {
        false => (PAY, "Moved.md", "Moved.md"),
        true => ("Closed", "Moved", "Moved/note.md"),
    };
    if is_folder {
        let rule = rule_of(world, PAY).unwrap();
        devices[0].write("Closed/note.md", "closed");
        world.settle(&mut devices);
        let change = |new: &mut PathRule| {
            new.restricted = true;
            new.entries.clone_from(&rule.entries);
        };
        let client = &devices[0].client;
        client
            .change_path_rule(&vault_id(), "Closed/", change)
            .unwrap();
        learn_access(world, &mut devices);
    }
    devices[who].rename(from, to);
    world.settle(&mut devices[who..=who]);
    let file = devices[who].root().join(comments(note));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, r#"{"version":1,"threads":{},"x":"quoted"}"#).unwrap();
    devices[who].restart();
    world.settle(&mut devices[who..=who]);
    (devices, note.to_owned())
}

fn waits(device: &mut Device, path: &str) -> bool {
    let waiting = device.engine().status().waiting;
    waiting.iter().any(|file| *file.path == *path)
}

fn has_rule_of_note(world: &World, rule: &str) -> bool {
    let note = rule_of(world, rule).unwrap();
    let comments = rule_of(world, &note.for_comments().path);
    note.restricted && comments.is_some_and(|comments| comments.is_same(&note.for_comments()))
}

#[test]
fn comments_get_the_restriction_of_their_note_before_they_are_sent() {
    for is_folder in [false, true] {
        let world = World::new();
        let (devices, note) = comment_after_rename(&world, 0, is_folder);
        assert!(devices[0].remote_tree().contains_key(&*comments(&note)));
        assert!(has_rule_of_note(
            &world,
            if is_folder { "Moved/" } else { &note }
        ));

        let world = World::new();
        let (mut devices, note) = comment_after_rename(&world, 2, is_folder);
        let comments = comments(&note);
        assert!(waits(&mut devices[2], &comments));
        devices[2].restart();
        world.settle(&mut devices[2..]);
        assert!(waits(&mut devices[2], &comments));
        assert!(!devices[2].remote_tree().contains_key(&*comments));
        assert!(devices[2].root().join(&comments).exists());

        learn_access(&world, &mut devices);
        assert!(has_rule_of_note(
            &world,
            if is_folder { "Moved/" } else { &note }
        ));
        assert!(devices[0].remote_tree().contains_key(&*comments));
        assert!(!waits(&mut devices[2], &comments));
    }
}

#[test]
fn comments_wait_no_longer_once_their_note_is_open() {
    let world = World::new();
    let (mut devices, note) = comment_after_rename(&world, 2, false);
    let client = devices[0].client.clone();
    let open = |rule: &mut PathRule| *rule = PathRule::none(note.clone());
    client.change_path_rule(&vault_id(), &note, open).unwrap();
    learn_access(&world, &mut devices[2..]);
    assert!(devices[2].remote_tree().contains_key(&*comments(&note)));
}

#[test]
fn comments_that_everyone_could_read_are_restricted_later() {
    let world = World::new();
    let mut devices = shared(&world);
    let rule = rule_of(&world, PAY).unwrap();
    let client = devices[0].client.clone();
    let vault = vault_id();
    client
        .put_rule(&vault, &PathRule::none(rule.for_comments().path))
        .unwrap();
    learn_access(&world, &mut devices);
    assert!(has_rule_of_note(&world, PAY));

    let mut narrow = rule.for_comments();
    narrow.entries.clear();
    client.put_rule(&vault, &narrow).unwrap();
    devices[0].restart();
    world.settle(&mut devices[..1]);
    assert!(!has_rule_of_note(&world, PAY), "the note can be next");
    learn_access(&world, &mut devices);
    assert!(has_rule_of_note(&world, PAY));
}
