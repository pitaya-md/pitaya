#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod computers;
mod start;

use std::{fs, sync::atomic::Ordering, time::Duration};

use gpui::{Entity, TestAppContext};
use pretty_assertions::assert_eq;
use sync::{Access, AccessLevel, AccessRule, Role, wire::EncryptionMode};
use sync_client::{InviteLink, Method};
use sync_test_server::{AccountChange, PlanLimits, Recorded, Rules, TestServer};
use sync_ui::{AccountState, SyncAccount};
use test_window::vault_path;
use workspace::AppStore;

use computers::{
    EMAIL, NO_SERVER, Network, OtherComputer, PASSWORD, PLANS, ThisComputer, address, register,
    server, wait_for_file,
};

const PLAN: &str = "# Plan\n\nCall Ada.\n";

#[gpui::test]
fn nothing_leaves_the_computer_while_sync_is_off(cx: &mut TestAppContext) {
    let server = server();
    let computer = ThisComputer::new(&server, &[("Plan.md", PLAN)], cx);
    computer.window.open_note("Plan.md", cx);
    computer.window.typed("Now. ", cx);
    assert_eq!(computer.summary(cx), None);
    assert!(!computer.window.shows("sync-status", cx));
    computer.account_page(cx).wait_for("sync.open");
    assert!(server.requests().is_empty());
}

#[gpui::test]
fn a_code_from_the_page_signs_in_and_uploads_the_vault(cx: &mut TestAppContext) {
    let server = server();
    let computer = ThisComputer::new(&server, &[("Plan.md", PLAN)], cx);
    let mut page = computer.page(cx);
    register(&server, EMAIL);
    page.set_up();
    page.wait_for("sync.sign-in");
    page.click("sync.sign-in");
    page.wait_for("sync.has-code");
    page.click("sync.has-code");
    page.fill("sync.code-from-page", "not the code");
    page.click("sync.use-code");
    page.wait_for("problem: This code is wrong or no longer counts. Open the page again.");
    let back = page.answer_of_the_page(EMAIL, PASSWORD);
    let (_, code) = back.split_once("code=").unwrap();
    let (code, _) = code.split_once('&').unwrap();
    page.fill("sync.code-from-page", code);
    page.click("sync.use-code");

    page.wait_for("sync.turn-on");
    server.set_plan(EMAIL, false);
    page.click("sync.turn-on");
    page.wait_for("sync.plans");
    page.click("sync.plans");
    assert_eq!(page.opened_address().as_deref(), Some(PLANS));
    server.set_plan(EMAIL, true);
    page.click("sync.turn-on");
    assert!(!page.shows("sync.plans"));
    computer.wait_for_summary("Synced", cx);
    let other = OtherComputer::join(&server, &[]);
    other.wait_for("Plan.md", PLAN);
    let vaults = other.client.vaults().unwrap();
    assert_eq!(vaults[0].encryption_mode, EncryptionMode::Managed);
    for secret in [PASSWORD, "Call Ada"] {
        assert!(!server.has_seen(secret), "the server saw {secret}");
    }
}

#[gpui::test]
fn a_private_vault_is_one_click_away(cx: &mut TestAppContext) {
    let server = server();
    server.set_rules(Rules {
        leads_in: true,
        ..Rules::default()
    });
    let computer = ThisComputer::new(&server, &[("Plan.md", PLAN)], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.wait_for("sync.mode-private");
    page.click("sync.mode-private");
    page.click("sync.turn-on");
    page.enter_password(PASSWORD);
    page.wait_for("sync.new-key");
    page.click("sync.key-done");
    assert!(page.shows("sync.new-key"), "it is not saved yet");
    page.click("sync.key-saved");
    page.click("sync.key-done");
    computer.wait_for_summary("Synced", cx);
    let other = OtherComputer::join(&server, &[]);
    let vaults = other.client.vaults().unwrap();
    assert_eq!(vaults[0].encryption_mode, EncryptionMode::EndToEnd);
}

#[gpui::test]
fn a_folder_without_own_notes_becomes_no_new_vault_by_itself(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let welcome = include_str!("../../../onboarding/src/welcome.md");
    let computer = ThisComputer::new(&server, &[("Welcome to Pitaya.md", welcome)], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.wait_for("sync.turn-on");
    page.click("sync.turn-on");
    assert!(page.shows("sync.turn-on"), "a vault was not chosen yet");

    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    wait_for_file(&computer.window.folder.path().join("Plan.md"), PLAN, cx);
}

#[gpui::test]
fn a_folder_asks_before_it_becomes_the_vault_with_its_name(cx: &mut TestAppContext) {
    let server = server();
    server.set_rules(Rules {
        leads_in: true,
        ..Rules::default()
    });
    let computer = ThisComputer::new(&server, &[("Plan.md", PLAN)], cx);
    let name = computer.window.folder.path().file_name().unwrap();
    let name = name.to_str().unwrap().to_owned();
    let other = OtherComputer::with_open_vault(&server, &name, &[("Home.md", "Home\n")]);

    let mut page = computer.page(cx);
    page.sign_in();
    page.wait_for("sync.is-same");
    page.click("sync.answer");
    assert!(page.shows("sync.is-same"), "nothing was answered yet");
    page.click("sync.is-another");
    page.click("sync.answer");
    assert!(page.shows("sync.mode-standard"));
    page.click("sync.setup-cancel");

    page.set_up();
    page.wait_for("sync.is-same");
    page.click("sync.is-same");
    page.click("sync.answer");
    computer.wait_for_summary("Synced", cx);
    wait_for_file(&computer.window.folder.path().join("Home.md"), "Home\n", cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    assert_eq!(other.client.vaults().unwrap().len(), 1);
}

#[gpui::test]
fn a_folder_with_notes_loses_none_in_a_vault_that_only_reads(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::with_open_vault(&server, "Notes", &[("Plan.md", PLAN)]);
    let vault = other.client.vaults().unwrap().remove(0).id;
    server.set_role(&vault, EMAIL, "viewer");
    let files = [("Plan.md", "Mine\n"), ("Own.md", "Own\n")];
    let computer = ThisComputer::new(&server, &files, cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("1 file cannot sync", cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    assert_eq!(computer.window.on_disk("Own.md").as_deref(), Some("Own\n"));
    let kept = computer.window.vault(cx).read_with(cx, |open, _| {
        let id = open.vault().recovered().unwrap().remove(0).id;
        open.vault().read_recovered(&id).unwrap()
    });
    assert_eq!(kept, b"Mine\n");
    assert!(!server.has_seen("Own\n"));
}

#[gpui::test]
fn an_excluded_folder_stays_on_this_computer(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Home.md", "Home\n")]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);

    let mut page = computer.content_page(cx);
    page.click("sync.exclude");
    page.fill("sync.out-search", "Work/Private");
    page.click("sync.out-pattern");
    page.click("sync.out-save");
    page.wait_for("sync.include-/Work/Private/");
    let window = &computer.window;
    window.write_outside("Work/Private/Diary.md", "Secret\n", cx);
    let vault = window.vault(cx);
    let moved = vault.update(cx, |vault, cx| {
        vault.rename(vault_path("Work"), vault_path("Job"), cx)
    });
    cx.run_until_parked();
    cx.foreground_executor().block_test(moved).unwrap();
    window.write_outside("Job/Plan.md", PLAN, cx);
    other.wait_for("Job/Plan.md", PLAN);
    assert!(!other.has("Work/Private"));
    assert!(!other.has("Job/Private"));

    let mut page = computer.content_page(cx);
    page.click("sync.include-/Job/Private/");
    other.wait_for("Job/Private/Diary.md", "Secret\n");
}

#[gpui::test]
fn a_person_decides_which_version_stays(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Home.md", "Home\n")]);
    let computer = ThisComputer::new(&server, &[("Home.md", "Here\n")], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.choose_the_vault_on_the_server();
    page.enter_password("not the password");
    page.wait_for("problem: This is not the password or the recovery key of the account.");
    page.enter_password(PASSWORD);
    computer.wait_for_summary("1 note needs a decision", cx);

    let mut page = computer.page(cx);
    page.wait_for("sync.keep-theirs-Home.md");
    page.click("sync.keep-theirs-Home.md");
    page.answer("Use the Other Version");
    computer.wait_for_summary("Synced", cx);
    assert_eq!(
        computer.window.on_disk("Home.md").as_deref(),
        Some("Home\n")
    );
}

#[gpui::test]
fn both_versions_show_before_a_person_keeps_one(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", "Theirs\n")]);
    let computer = ThisComputer::new(&server, &[("Plan.md", "Mine\n")], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("1 note needs a decision", cx);

    let mut page = computer.page(cx);
    page.wait_for("sync.compare-Plan.md");
    page.click("sync.compare-Plan.md");
    computer.wait_to_see("conflict.changes", cx);
    computer.window.click("conflict.use", cx);
    computer.wait_for_summary("Synced", cx);
    other.wait_for("Plan.md", "Mine\n");
    assert!(!computer.window.shows("sync-conflicts", cx));
    assert!(computer.window.shows("sync-status", cx));
}

#[gpui::test]
fn a_version_from_the_server_can_be_restored(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    other.write("Plan.md", "Gone\n", 2);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    assert_eq!(
        computer.window.on_disk("Plan.md").as_deref(),
        Some("Gone\n")
    );

    computer.window.open_note("Plan.md", cx);
    computer.run("sync.show-version-history", cx);
    computer.window.click("history.restore", cx);
    assert_eq!(computer.window.text(cx), PLAN);
    other.wait_for("Plan.md", PLAN);
}

#[gpui::test]
fn a_note_that_only_the_server_has_comes_back(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN), ("Home.md", "Home\n")]);
    other.delete("Plan.md");
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    assert_eq!(computer.window.on_disk("Plan.md"), None);

    computer.run("sync.open-deleted", cx);
    computer.wait_to_see("deleted.text", cx);
    assert!(computer.window.shows("deleted.delete", cx));
    computer.window.click("deleted.restore", cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    assert!(!computer.window.shows("deleted.restore", cx));
    other.wait_for("Plan.md", PLAN);
}

#[gpui::test]
fn a_restore_from_the_server_replaces_no_file(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN), ("Home.md", "Home\n")]);
    other.delete("Plan.md");
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    computer.run("sync.open-deleted", cx);
    computer.wait_to_see("deleted.text", cx);
    computer.window.write_outside("Plan.md", "Mine\n", cx);
    computer.window.click("deleted.restore", cx);
    assert_eq!(
        computer.window.on_disk("Plan.md").as_deref(),
        Some("Mine\n")
    );
}

#[gpui::test]
fn an_empty_last_version_is_not_restored(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", ""), ("Home.md", "Home\n")]);
    other.delete("Plan.md");
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    computer.run("sync.open-deleted", cx);
    computer.wait_to_see("deleted.restore", cx);
    computer.window.click("deleted.restore", cx);
    assert_eq!(computer.window.on_disk("Plan.md"), None);
    assert!(computer.window.shows("deleted.restore", cx));
}

#[gpui::test]
fn nobody_signs_in_before_the_named_server_answers(cx: &mut TestAppContext) {
    let server = server();
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.set_up();
    page.wait_for("sync.sign-in");
    page.click("sync.change-server");
    assert!(!page.shows("sync.sign-in"));
    page.fill("sync.server-address", NO_SERVER);
    page.click("sync.use-server");
    assert!(!page.shows("sync.sign-in"));
    page.fill("sync.server-address", "https://notes.invalid");
    page.click("sync.use-server");
    page.wait_for("sync.sign-in");
}

#[gpui::test]
fn the_notes_stay_when_the_account_is_deleted(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);

    server.delete_account(EMAIL);
    computer.window.write_outside("Later.md", "Later\n", cx);
    computer.wait_for_summary("This account was deleted", cx);
    for _ in 0..2 {
        assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
        assert_eq!(
            computer.window.on_disk("Later.md").as_deref(),
            Some("Later\n")
        );
        computer.open_again(cx);
        computer.wait_for_summary("This account was deleted", cx);
    }
}

#[gpui::test]
fn signing_out_stops_sync_and_signing_in_goes_on(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    computer.window.listen(cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    assert!(computer.window.said(cx).is_empty());

    computer.account_page(cx).click("sync.sign-out");
    computer.wait_for_summary("Sign in to sync", cx);
    assert_eq!(computer.window.said(cx), ["Sign in to sync"]);
    assert_eq!(computer.account_state(cx), AccountState::SignedOut);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));

    computer.run("sync.log", cx);
    computer.wait_to_see("sync-log", cx);
    cx.run_until_parked();
    computer.window.click("log.copy", cx);
    let log = cx.read_from_clipboard().and_then(|copied| copied.text());
    assert!(log.is_some_and(|log| log.contains(" Downloaded Plan.md\n")));

    let mut page = computer.page(cx);
    page.sign_in();
    page.enter_password(PASSWORD);
    computer.wait_for_summary("Synced", cx);
    let said = computer.window.said(cx);
    assert_eq!(
        said,
        ["Enter your password to sync", "Sign in to sync", "Synced"]
    );
    let mut page = computer.page(cx);
    page.click("sync.on-switch");
    computer.wait_for_summary("Sync is off", cx);
}

#[gpui::test]
fn a_person_who_may_only_view_writes_nothing_and_loses_nothing(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    computer.window.open_note("Plan.md", cx);
    assert!(!computer.window.shows("note-notice", cx));

    server.set_offline("This Computer", true);
    computer.window.typed("Written offline. ", cx);
    computer.window.save(cx);
    let written = computer.window.on_disk("Plan.md").unwrap();
    assert!(written.contains("Written offline."));
    computer.set_access(&server, Access::READ_ONLY, cx);
    server.set_offline("This Computer", false);
    computer.run("sync.now", cx);

    let is_undone = |computer: &ThisComputer, cx: &mut TestAppContext| {
        computer.window.on_disk("Plan.md").as_deref() == Some(PLAN)
            && computer.window.shows("toast", cx)
    };
    computer.wait_until("the undone text", is_undone, cx);
    let vault = computer.window.vault(cx);
    let kept = vault.read_with(cx, |open, _| {
        let id = open.vault().recovered().unwrap().remove(0).id;
        open.vault().read_recovered(&id).unwrap()
    });
    assert_eq!(String::from_utf8(kept).unwrap(), written);
    drop(vault);

    assert!(computer.window.shows("note-notice", cx));
    computer.window.typed("Not here. ", cx);
    assert_eq!(computer.window.text(cx), PLAN);
    assert!(!computer.can_write("New.md", cx));
    assert!(!computer.has_full_access(cx));

    server.set_offline("This Computer", true);
    computer.open_again(cx);
    let is_refused =
        |computer: &ThisComputer, cx: &mut TestAppContext| !computer.can_write("Plan.md", cx);
    computer.wait_until("the last known access", is_refused, cx);
    computer.unlink(cx);
    let is_free =
        |computer: &ThisComputer, cx: &mut TestAppContext| computer.can_write("Plan.md", cx);
    computer.wait_until("the vault to be free", is_free, cx);
}

#[gpui::test]
fn notes_that_a_person_lost_are_told_once_and_keep_all_text(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN), ("Pay.md", "Pay\n")]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    computer.window.open_note("Plan.md", cx);

    server.set_offline("This Computer", true);
    computer.window.typed("Saved offline. ", cx);
    computer.window.save(cx);
    computer.window.typed("Still typing. ", cx);
    let closed = |path: &str| AccessRule {
        path: vault_path(path).to_string(),
        level: AccessLevel::None,
    };
    let access = Access::Limited {
        base: AccessLevel::Edit,
        rules: vec![closed("Plan.md"), closed("Pay.md")],
    };
    computer.set_access(&server, access, cx);
    server.set_offline("This Computer", false);
    computer.run("sync.now", cx);

    let is_away = |path: &'static str| {
        move |computer: &ThisComputer, _: &mut TestAppContext| {
            computer.window.on_disk(path).is_none()
        }
    };
    computer.wait_until("the closed note", is_away("Pay.md"), cx);
    computer.wait_until("the open note", is_away("Plan.md"), cx);
    assert!(!computer.window.shows("toast", cx));
    let is_told = |computer: &ThisComputer, cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        computer.window.shows("toast", cx)
    };
    computer.wait_until("the notice", is_told, cx);

    let vault = computer.window.vault(cx);
    let vault = vault.read_with(cx, |open, _| open.vault().clone());
    assert_eq!(vault.trash().unwrap().len(), 2);
    let recovered = vault.recovered().unwrap().remove(0).id;
    let typed = String::from_utf8(vault.read_recovered(&recovered).unwrap()).unwrap();
    assert!(typed.starts_with("Saved offline. Still typing. "));
}

#[gpui::test]
fn a_vault_of_the_account_downloads_only_into_a_new_folder(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[("Mine.md", "Mine\n")], cx);
    computer.vaults_page(cx);
    let asked_for_list =
        |asked: &Recorded| asked.method == Method::Get && asked.target == "/vaults/v1/";
    assert!(!server.requests().iter().any(asked_for_list));
    computer.page(cx).sign_in();

    let mut vaults = computer.vaults_page(cx);
    let folder = tempfile::tempdir().unwrap();
    vaults.wait_for("vaults.download-Notes");
    vaults.click("vaults.download-Notes");
    vaults.enter_password(PASSWORD);
    vaults.choose_new_folder(computer.window.folder.path());
    vaults.wait_for("vaults.download-Notes");
    assert_eq!(computer.window.on_disk("Plan.md"), None);

    let notes = folder.path().join("Notes");
    vaults.click("vaults.download-Notes");
    vaults.choose_new_folder(&notes);
    vaults.wait_until_gone("vaults.download-Notes");
    wait_for_file(&notes.join("Plan.md"), PLAN, cx);
    assert_eq!(computer.window.on_disk("Plan.md"), None);

    let mut vaults = computer.vaults_page(cx);
    vaults.choose_in_menu("vaults.menu-Notes", 2);
    vaults.answer("Stop Syncing");
    vaults.wait_for("vaults.download-Notes");
    fs::write(notes.join("Later.md"), "Later\n").unwrap();
    cx.run_until_parked();
    assert!(!other.has("Later.md"));
    assert!(notes.join("Plan.md").exists());
}

#[gpui::test]
fn a_new_vault_goes_to_the_account_or_stays_here(cx: &mut TestAppContext) {
    let server = server();
    register(&server, EMAIL);
    let computer = ThisComputer::new(&server, &[], cx);
    computer.page(cx).sign_in();
    let folder = tempfile::tempdir().unwrap();
    let mut vaults = computer.vaults_page(cx);
    computer.run("vault.create", cx);
    vaults.wait_for("vault.place");
    vaults.click("vault.create");
    vaults.wait_for("problem: Give the vault a name");
    vaults.fill("vault.name", "Recipes");
    vaults.click("start.change");
    vaults.choose_folder(folder.path());
    server.set_plan(EMAIL, false);
    vaults.click("vault.create");
    vaults.wait_for("vault.plans");
    server.set_plan(EMAIL, true);
    vaults.click("vault.create");
    vaults.wait_until_gone("vault.create");
    let recipes = folder.path().join("Recipes");
    fs::write(recipes.join("Plan.md"), PLAN).unwrap();
    let other = OtherComputer::join(&server, &[]);
    computer.wait_until("the note", |_, _| other.has("Plan.md"), cx);

    let mut vaults = computer.vaults_page(cx);
    let asked = server.requests().len();
    vaults.click("vaults.new");
    vaults.fill("vault.name", "Diary");
    vaults.click("start.change");
    vaults.choose_folder(folder.path());
    vaults.choose_in_menu("vault.account", 1);
    assert!(!vaults.shows("vault.protection"));
    vaults.click("vault.create");
    vaults.wait_until_gone("vault.create");
    assert!(folder.path().join("Diary").is_dir());
    let is_new = |asked: &Recorded| asked.method == Method::Post && asked.target == "/vaults/v1/";
    assert!(!server.requests()[asked..].iter().any(is_new));
}

#[gpui::test]
fn two_folders_never_sync_the_same_vault(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    let folder = tempfile::tempdir().unwrap();
    let state = ".pitaya/sync.json";
    fs::create_dir(folder.path().join(".pitaya")).unwrap();
    let linked = computer.window.on_disk(state).unwrap();
    fs::write(folder.path().join(state), &linked).unwrap();
    cx.update(|cx| AppStore::remember_vault(folder.path(), None, folder.path(), cx));

    let mut page = computer.page(cx);
    page.click("sync.on-switch");
    let is_off = |computer: &ThisComputer| computer.window.on_disk(state).unwrap() != linked;
    computer.wait_until("sync is off", |computer, _| is_off(computer), cx);
    computer.wait_until(
        "the switch",
        |computer, cx| computer.summary(cx).as_deref() != Some("Synced"),
        cx,
    );
    let mut page = computer.page(cx);
    page.click("sync.on-switch");
    let refused = |computer: &ThisComputer, cx: &mut TestAppContext| {
        computer.other_folder(cx).as_deref() == Some(folder.path())
    };
    computer.wait_until("the other folder", refused, cx);
    assert!(is_off(&computer));

    fs::remove_file(folder.path().join(state)).unwrap();
    computer.page(cx).click("sync.on-switch");
    computer.wait_for_summary("Synced", cx);

    fs::write(folder.path().join(state), &linked).unwrap();
    computer.open_again(cx);
    computer.wait_for_summary("Not syncing in this folder", cx);
    assert!(refused(&computer, cx));
    computer.wait_until("sync is off", |computer, _| is_off(computer), cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
}

#[gpui::test]
fn deleting_on_the_server_needs_the_name_and_keeps_the_files_of_computers(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    computer.page(cx).sign_in();
    let mut vaults = computer.vaults_page(cx);
    vaults.wait_for("vaults.more-Notes");
    vaults.choose_in_menu("vaults.more-Notes", 1);
    let is_deleted = || {
        let requests = server.requests();
        requests.iter().any(|asked| asked.method == Method::Delete)
    };
    vaults.fill("vaults.delete-name", "Note");
    vaults.click("vaults.delete");
    assert!(!is_deleted());
    vaults.fill("vaults.delete-name", "Notes");
    vaults.click("vaults.delete");
    vaults.wait_until_gone("vaults.more-Notes");
    assert!(is_deleted());
    other.wait_until_refused();
    assert!(other.has("Plan.md"));
}

#[gpui::test]
fn a_vault_waits_for_its_person_while_another_one_is_signed_in(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let eve = register(&server, "eve@example.org");
    let invite: InviteLink = other.invite("eve@example.org").parse().unwrap();
    eve.accept_invite_link(&invite.secrets).unwrap();
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    assert!(computer.has_full_access(cx));

    computer.account_page(cx).click("sync.sign-out");
    let mut page = computer.page(cx);
    page.set_up_as("eve@example.org", PASSWORD);
    let first = |cx: &mut TestAppContext| cx.update(|cx| SyncAccount::on(&address(), cx));
    let is_in = |account: &Entity<SyncAccount>, cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| account.signed_in().is_some())
    };
    let eve = first(cx);
    computer.wait_until("the other account", |_, cx| is_in(&eve, cx), cx);
    computer.wait_for_summary("Sign in to sync", cx);
    computer.window.write_outside("New.md", "New\n", cx);
    computer.open_again(cx);
    computer.wait_for_summary("Sign in to sync", cx);
    assert!(!other.has("New.md"), "it went up as someone else");

    let mut page = computer.page(cx);
    page.sign_in();
    page.enter_password(PASSWORD);
    computer.wait_for_summary("Synced", cx);
    assert!(is_in(&eve, cx), "one account took the place of the other");
    assert!(computer.has_full_access(cx));
    other.wait_for("New.md", "New\n");

    let mut account = computer.account_page(cx);
    account.wait_for("sync.choose-account");
    account.choose_in_menu("sync.choose-account", 1);
    account.click("sync.sign-out");
    computer.wait_until("the end of the first one", |_, cx| !is_in(&eve, cx), cx);
    account.wait_until_gone("sync.choose-account");
    computer.window.write_outside("Later.md", "Later\n", cx);
    other.wait_for("Later.md", "Later\n");
    computer.open_again(cx);
    computer.wait_for_summary("Synced", cx);
}

#[gpui::test]
fn sync_goes_on_when_someone_is_invited_again(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let link = other.invite("eve@example.org");
    register(&server, "eve@example.org");
    let computer = ThisComputer::new(&server, &[], cx);
    computer.page(cx).set_up_as("eve@example.org", PASSWORD);
    let mut vaults = computer.vaults_page(cx);
    vaults.open_link(&link.replace("https://sync.invalid/", "pitaya://"));
    vaults.click("vaults.open-invite");
    vaults.wait_for("vaults.accept-invite");
    vaults.click("vaults.accept-invite");
    vaults.enter_password(PASSWORD);
    vaults.wait_until_gone("vaults.accept-invite");
    computer.page(cx).join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);

    other.remove_member("eve@example.org");
    computer.open_again(cx);
    computer.wait_for_summary("No access to the vault on the server", cx);
    assert!(!computer.has_full_access(cx));
    let written = "# Plan\n\nWritten without access.\n";
    computer.window.write_outside("Plan.md", written, cx);

    other.pause();
    other.invite_as("eve@example.org", Role::Viewer);
    let mut vaults = computer.vaults_page(cx);
    vaults.wait_for("vaults.accept-Notes");
    vaults.click("vaults.accept-Notes");
    computer.wait_for_summary("Waiting for access", cx);
    other.resume();
    let is_synced = |computer: &ThisComputer, cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(60));
        computer.summary(cx).as_deref() == Some("Synced")
    };
    computer.wait_until("the key", is_synced, cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    let kept = computer.window.vault(cx).read_with(cx, |open, _| {
        let id = open.vault().recovered().unwrap().remove(0).id;
        open.vault().read_recovered(&id).unwrap()
    });
    assert_eq!(String::from_utf8(kept).unwrap(), written);
    assert!(computer.window.shows("toast", cx), "nobody told the person");
}

#[gpui::test]
fn a_link_shows_an_invitation_and_only_the_person_accepts_it(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let link = other.invite("eve@example.org");
    let (address, key) = link.split_once("#k=").unwrap();
    let (_, token) = address.rsplit_once('/').unwrap();
    let computer = ThisComputer::new(&server, &[], cx);
    let mut vaults = computer.vaults_page(cx);
    server.forget_requests();
    vaults.open_link(&format!(
        "pitaya://invite/{token}?server=https://sync.invalid#k={key}"
    ));
    vaults.wait_for("vaults.open-invite");
    assert!(server.requests().is_empty(), "nobody agreed to ask");

    vaults.click("vaults.open-invite");
    vaults.wait_for("sync.sign-in");
    vaults.click("vaults.accept-invite");
    let has_accepted = |asked: &Recorded| asked.target.ends_with("/invites/accept");
    register(&server, "eve@example.org");
    vaults.sign_in_as("eve@example.org", PASSWORD);
    vaults.wait_until_gone("sync.sign-in");
    assert!(!server.requests().iter().any(has_accepted));
    vaults.click("vaults.accept-invite");
    vaults.enter_password(PASSWORD);
    vaults.wait_until_gone("vaults.accept-invite");
    vaults.wait_for("vaults.download-Notes");

    vaults.answer("Download…");
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().join("Notes");
    vaults.choose_new_folder(&notes);
    wait_for_file(&notes.join("Plan.md"), PLAN, cx);
    assert!(!server.has_seen(key), "the server saw the key of the link");
}

#[gpui::test]
fn an_invitation_without_the_link_waits_for_a_member(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    other.invite("eve@example.org");
    register(&server, "eve@example.org");
    let computer = ThisComputer::new(&server, &[], cx);
    computer.page(cx).set_up_as("eve@example.org", PASSWORD);
    let mut vaults = computer.vaults_page(cx);
    vaults.wait_for("vaults.accept-Notes");
    vaults.click("vaults.accept-Notes");
    vaults.enter_password(PASSWORD);
    vaults.wait_until_gone("vaults.accept-Notes");
    vaults.wait_for("vaults.download-Notes");
}

/// Two folders with a note of the same name change their names with each other.
fn trade_folders(computer: &ThisComputer, cx: &mut TestAppContext) {
    let vault = computer.window.vault(cx);
    for (from, to) in [("Pay", "Between"), ("Plans", "Pay"), ("Between", "Plans")] {
        let renamed = vault.update(cx, |vault, cx| {
            vault.rename(vault_path(from), vault_path(to), cx)
        });
        cx.run_until_parked();
        cx.foreground_executor().block_test(renamed).unwrap();
    }
}

const FOLDERS: [(&str, &str); 2] = [("Pay/a.md", "Secret\n"), ("Plans/a.md", PLAN)];

fn owner_after_a_trade(
    server: &TestServer,
    cx: &mut TestAppContext,
) -> (OtherComputer, ThisComputer) {
    let other = OtherComputer::create(server, &[]);
    let computer = ThisComputer::new(server, &FOLDERS, cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    other.restrict("Pay/", None);
    computer.open_again(cx);
    computer.wait_for_summary("Synced", cx);

    trade_folders(&computer, cx);
    let is_told = |computer: &ThisComputer, cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        computer.window.shows("toast.action", cx)
    };
    computer.wait_until("the notice", is_told, cx);
    assert!(other.is_restricted("Pay/") && other.is_restricted("Plans/"));
    cx.update(|cx| cx.reset_prompt_builder());
    (other, computer)
}

#[gpui::test]
fn an_owner_opens_a_folder_that_traded_names_again(cx: &mut TestAppContext) {
    let server = server();
    let (other, computer) = owner_after_a_trade(&server, cx);
    computer.window.write_outside("Pay/new.md", "New\n", cx);
    computer.window.rescan(cx);
    computer.window.click("toast.action", cx);
    let (_, message) = cx.pending_prompt().unwrap();
    assert!(
        message.starts_with("This also opens 1 file that was not there"),
        "{message}"
    );
    assert!(other.is_restricted("Pay/"));
    computer.window.answer("Open Folder", cx);
    let is_open = |_: &ThisComputer, _: &mut TestAppContext| !other.is_restricted("Pay/");
    computer.wait_until("the open folder", is_open, cx);
    assert!(other.is_restricted("Plans/"));
}

#[gpui::test]
fn an_old_notice_does_not_open_a_folder_whose_access_changed(cx: &mut TestAppContext) {
    let server = server();
    let (other, computer) = owner_after_a_trade(&server, cx);
    computer.window.listen(cx);
    other.restrict("Pay/", Some(EMAIL));
    computer.window.click("toast.action", cx);
    let (_, message) = cx.pending_prompt().unwrap();
    assert!(!message.contains("This also opens"), "{message}");
    computer.window.answer("Open Folder", cx);
    let is_told = |computer: &ThisComputer, cx: &mut TestAppContext| {
        let said = computer.window.said(cx);
        said.iter().any(|words| words.contains("was not opened"))
    };
    computer.wait_until("the reason", is_told, cx);
    assert!(other.is_restricted("Pay/"));
}

#[gpui::test]
fn an_editor_undoes_a_trade_that_would_open_notes(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[]);
    let link = other.invite("eve@example.org");
    register(&server, "eve@example.org");
    let computer = ThisComputer::new(&server, &FOLDERS, cx);
    computer.page(cx).set_up_as("eve@example.org", PASSWORD);
    let mut vaults = computer.vaults_page(cx);
    vaults.open_link(&link.replace("https://sync.invalid/", "pitaya://"));
    vaults.click("vaults.open-invite");
    vaults.wait_for("vaults.accept-invite");
    vaults.click("vaults.accept-invite");
    vaults.enter_password(PASSWORD);
    vaults.wait_until_gone("vaults.accept-invite");
    computer.page(cx).join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    other.restrict("Pay/", Some("eve@example.org"));
    computer.open_again(cx);
    computer.wait_for_summary("Synced", cx);

    trade_folders(&computer, cx);
    let is_told = |computer: &ThisComputer, cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        computer.window.shows("toast.action", cx)
    };
    computer.wait_until("the notice", is_told, cx);
    assert_eq!(
        computer.window.on_disk("Plans/a.md").as_deref(),
        Some("Secret\n")
    );
    computer.window.click("toast.action", cx);
    let is_back = |computer: &ThisComputer, _: &mut TestAppContext| {
        computer.window.on_disk("Plans/a.md").as_deref() == Some(PLAN)
    };
    computer.wait_until("the old names", is_back, cx);
    computer.wait_for_summary("Synced", cx);
    assert_eq!(
        computer.window.on_disk("Pay/a.md").as_deref(),
        Some("Secret\n")
    );
}

#[gpui::test]
fn the_account_changes_only_in_the_browser(cx: &mut TestAppContext) {
    let server = server();
    server.set_rules(Rules {
        plan_limits: Some(PlanLimits {
            bytes: 100 << 20,
            vaults: 3,
            devices: 5,
        }),
        ..Rules::default()
    });
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.choose_the_vault_on_the_server();
    page.wait_for("sync.forgot");
    page.click("sync.forgot");
    let forgotten = format!("{}/account#forgot=ada%40example.org", address());
    computer.wait_until(
        "the page",
        |_, cx| cx.opened_url().as_ref() == Some(&forgotten),
        cx,
    );
    page.enter_password(PASSWORD);
    computer.wait_for_summary("Synced", cx);

    let mut account = computer.account_page(cx);
    account.wait_for("sync.usage");
    account.click("sync.manage");
    let signed_in = format!("{}/account#code=", address());
    let has_opened = |_: &ThisComputer, cx: &mut TestAppContext| {
        cx.opened_url()
            .is_some_and(|page| page.starts_with(&signed_in))
    };
    computer.wait_until("the page of the account", has_opened, cx);

    let change = AccountChange {
        email: Some("king@example.org".to_owned()),
        ..AccountChange::default()
    };
    server.change_account(EMAIL, change);
    account.leave_and_come_back();
    let has_changed = |computer: &ThisComputer, cx: &mut TestAppContext| matches!(computer.account_state(cx), AccountState::SignedIn(account) if account.email == "king@example.org");
    computer.wait_until("the new email", has_changed, cx);

    server.revoke_sessions();
    account.leave_and_come_back();
    let is_out = |computer: &ThisComputer, cx: &mut TestAppContext| {
        computer.account_state(cx) == AccountState::SignedOut
    };
    computer.wait_until("the end of the session", is_out, cx);
}

#[gpui::test]
fn the_owner_of_a_full_vault_makes_room_and_the_notes_go_up(cx: &mut TestAppContext) {
    let server = server();
    server.set_rules(Rules {
        plan_limits: Some(PlanLimits {
            bytes: 2500,
            vaults: 3,
            devices: 5,
        }),
        ..Rules::default()
    });
    let text = |line: &str| format!("{}\n{line}\n", "word ".repeat(120));
    let other = OtherComputer::create(&server, &[("Plan.md", &text("one"))]);
    other.write("Plan.md", &text("two"), 2);
    other.write("Plan.md", &text("three"), 3);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    fs::write(computer.window.folder.path().join("New.md"), text("new")).unwrap();
    computer.wait_for_summary("The vault is full on the server", cx);

    let mut page = computer.page(cx);
    page.wait_for("sync.free-space");
    page.click("sync.free-space");
    page.wait_for("sync.clean-up");
    page.click("sync.clean-up");
    page.answer("Cancel");
    page.click("sync.clean-up");
    page.answer("Remove");
    page.wait_for("sync.freed");
    assert!(!page.shows("sync.clean-up"));
    computer.wait_for_summary("Synced", cx);
    other.wait_for("New.md", &text("new"));
}

#[gpui::test]
fn a_new_vault_that_the_account_has_no_room_for_says_so_first(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Home.md", "Home\n")]);
    let allow = |bytes, vaults| {
        server.set_rules(Rules {
            plan_limits: Some(PlanLimits {
                bytes,
                vaults,
                devices: 5,
            }),
            ..Rules::default()
        });
    };
    allow(1000, 1);
    let long = "word ".repeat(300);
    let computer = ThisComputer::new(&server, &[("Plan.md", &long)], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.wait_for("sync.no-room");
    page.click("sync.plans");
    assert_eq!(page.opened_address().as_deref(), Some(PLANS));
    page.click("sync.turn-on");
    page.wait_for("problem: This account has as many vaults on the server as it can have");

    allow(1000, 2);
    page.click("sync.turn-on");
    computer.wait_for_summary("The vault is full on the server", cx);

    allow(100_000, 2);
    page.open_link("pitaya://sync/checkout-complete");
    computer.wait_for_summary("Synced", cx);
}

#[gpui::test]
fn what_does_not_fit_can_stay_on_this_computer(cx: &mut TestAppContext) {
    let server = server();
    server.set_rules(Rules {
        plan_limits: Some(PlanLimits {
            bytes: 1000,
            vaults: 2,
            devices: 5,
        }),
        ..Rules::default()
    });
    let other = OtherComputer::create(&server, &[("Home.md", "Home\n")]);
    let film = "film ".repeat(300);
    let files = [("Work/Film.mov", film.as_str()), ("Work/Plan.md", PLAN)];
    let computer = ThisComputer::new(&server, &files, cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.wait_for("sync.no-room");
    page.click("sync.exclude");
    page.click("sync.open-Work");
    page.click("sync.out-Work/Film.mov");
    page.click("sync.out-save");
    assert!(!page.shows("sync.no-room"));
    page.click("sync.turn-on");
    computer.wait_for_summary("Synced", cx);
    let vaults = other.client.vaults().unwrap();
    let vault = vaults.iter().find(|vault| vault.name != "Notes").unwrap();
    let files = server.files(&vault.id);
    let sent: Vec<_> = files.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(sent, ["Work/Plan.md"]);
}

#[gpui::test]
fn another_protection_makes_a_new_vault_and_keeps_the_old_one(cx: &mut TestAppContext) {
    let server = server();
    let files = [("Home.md", "Home\n"), ("Film.mov", "film")];
    let other = OtherComputer::with_open_vault(&server, "Notes", &files);
    let computer = ThisComputer::new(&server, &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    fs::write(computer.window.folder.path().join("Plan.md"), PLAN).unwrap();
    computer.wait_until("the plan", |_, _| other.has("Plan.md"), cx);
    computer.wait_for_summary("Synced", cx);
    computer.exclude("Film.mov", cx);
    computer.wait_for_summary("Synced", cx);

    let old = other.client.vaults().unwrap().remove(0);
    let mut page = computer.page(cx);
    page.wait_for("sync.protection-row");
    page.click("sync.protection-row");
    page.wait_for("sync.stays-behind");
    other.write("Late.md", "late", 1);
    computer.wait_until(
        "the late note",
        |computer, _| computer.window.on_disk("Late.md").is_some(),
        cx,
    );
    let mut page = computer.page(cx);
    page.recreate();
    computer.wait_for_summary("Synced", cx);

    let vaults = other.client.vaults().unwrap();
    let new = vaults.iter().find(|vault| vault.id != old.id).unwrap();
    assert_eq!(new.name, "Notes 2");
    assert_eq!(new.encryption_mode, EncryptionMode::EndToEnd);
    let paths = |vault| {
        let files = server.files(vault).into_iter();
        let mut paths: Vec<_> = files.map(|(path, _)| path).collect();
        paths.sort();
        paths
    };
    assert_eq!(paths(&new.id), ["Home.md", "Late.md", "Plan.md"]);
    assert_eq!(
        paths(&old.id),
        ["Film.mov", "Home.md", "Late.md", "Plan.md"]
    );
}

#[gpui::test]
fn a_vault_goes_to_the_second_account_that_the_person_chooses(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    register(&server, "eve@example.org");
    let computer = ThisComputer::new(&server, &[], cx);
    computer.page(cx).set_up_as("eve@example.org", PASSWORD);
    let mut account = computer.account_page(cx);
    account.wait_for("sync.add-account");
    assert!(!account.shows("sync.choose-account"));
    account.click("sync.add-account");
    account.sign_in_as(EMAIL, PASSWORD);
    account.wait_for("sync.choose-account");

    let mut page = computer.page(cx);
    page.set_up();
    page.wait_for("sync.with-account");
    page.choose_in_menu("sync.with-account", 2);
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);
    assert!(
        matches!(computer.account_state(cx), AccountState::SignedIn(account) if account.email == EMAIL)
    );
    computer.window.write_outside("New.md", "New\n", cx);
    other.wait_for("New.md", "New\n");
    computer.open_again(cx);
    computer.wait_for_summary("Synced", cx);
}

#[gpui::test]
fn the_app_starts_with_the_account_of_each_vault(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    register(&server, "eve@example.org");
    let files = [(".pitaya/sync.json", &*other.linked())];
    let emails = ["eve@example.org", EMAIL];
    let computer = ThisComputer::with_accounts(&server, &emails, &files, cx);
    computer.wait_for_summary("Synced", cx);
    assert_eq!(computer.window.on_disk("Plan.md").as_deref(), Some(PLAN));
    computer.account_page(cx).wait_for("sync.choose-account");
}

#[gpui::test]
fn an_engine_that_failed_starts_again_until_it_keeps_failing(cx: &mut TestAppContext) {
    let server = server();
    let other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let network = Network::new(&server);
    let computer = ThisComputer::over(network.clone(), &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);

    network.defects.store(1, Ordering::SeqCst);
    other.write("New.md", "New\n", 1);
    computer.run("sync.now", cx);
    computer.wait_until(
        "the new note",
        |computer, _| computer.window.on_disk("New.md").is_some(),
        cx,
    );
    assert_eq!(network.defects.load(Ordering::SeqCst), 0);
    computer.wait_for_summary("Synced", cx);

    network.defects.store(usize::MAX, Ordering::SeqCst);
    computer.run("sync.now", cx);
    computer.wait_for_summary("Sync stopped", cx);
    network.defects.store(0, Ordering::SeqCst);
    computer.run("sync.now", cx);
    computer.wait_for_summary("Synced", cx);
}

#[gpui::test]
fn a_person_without_a_network_sees_what_waits(cx: &mut TestAppContext) {
    let server = server();
    let _other = OtherComputer::create(&server, &[("Plan.md", PLAN)]);
    let network = Network::new(&server);
    let computer = ThisComputer::over(network.clone(), &[], cx);
    let mut page = computer.page(cx);
    page.sign_in();
    page.join_the_vault_on_the_server();
    computer.wait_for_summary("Synced", cx);

    network.is_offline.store(true, Ordering::SeqCst);
    computer.run("sync.now", cx);
    computer.wait_for_summary("Offline", cx);
    computer.window.write_outside("New.md", "New\n", cx);
    computer.page(cx).wait_for("sync.held-up-New.md");

    network.is_offline.store(false, Ordering::SeqCst);
    computer.run("sync.now", cx);
    computer.wait_for_summary("Synced", cx);
    assert!(!computer.page(cx).shows("sync.held-up-New.md"));
}
