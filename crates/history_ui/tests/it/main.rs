#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::sync::Mutex;

use gpui::{App, TestAppContext};
use history_ui::{RemoteDeleted, RemoteHistory, RemoteVersion, RemoteVersions};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use vault::{Vault, VaultPath};
use workspace::{Commands, actions::MoveToTrash};

const PLAN: &str = "# Plan\n\nCall Ada.\n";

fn init(cx: &mut App) {
    history_ui::init(cx).unwrap();
}

fn vault(window: &TestWindow, cx: &TestAppContext) -> Vault {
    let vault = window.vault(cx);
    vault.read_with(cx, |vault, _| vault.vault().clone())
}

fn run(command: &str, window: &TestWindow, cx: &mut TestAppContext) {
    window.update(cx, |_, window, cx| {
        let command = Commands::get(command, cx).unwrap();
        window.dispatch_action(command.action().boxed_clone(), cx);
    });
    cx.run_until_parked();
}

fn show_deleted_notes(window: &TestWindow, cx: &mut TestAppContext) {
    run("sync.open-deleted", window, cx);
    assert!(window.shows("deleted-notes", cx));
}

#[gpui::test]
fn a_deleted_note_comes_back(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Projects/Plan.md", "# Plan")], init, cx);
    window.open_note("Projects/Plan.md", cx);
    window.act(MoveToTrash, cx);
    assert_eq!(window.on_disk("Projects/Plan.md"), None);

    show_deleted_notes(&window, cx);
    assert!(window.shows("deleted.text", cx));
    window.click("deleted.restore", cx);
    assert_eq!(window.on_disk("Projects/Plan.md").unwrap(), "# Plan");
    assert_eq!(window.text(cx), "# Plan");
    assert!(!window.shows("deleted.restore", cx));
}

#[gpui::test]
fn a_deleted_folder_goes_for_good_after_a_question(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Old/a.md", "A"), ("b.md", "B")], init, cx);
    let vault = vault(&window, cx);
    vault.delete(&vault_path("b.md")).unwrap();
    vault.delete(&vault_path("Old")).unwrap();
    show_deleted_notes(&window, cx);
    assert!(window.shows("deleted.files", cx));
    for (answer, left) in [("Keep", 2), ("Delete", 1)] {
        window.click("deleted.delete", cx);
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        assert_eq!(vault.trash().unwrap().len(), left);
    }
    assert_eq!(vault.trash().unwrap()[0].path, vault_path("b.md"));
}

struct OnServer;

impl RemoteVersions for OnServer {
    fn versions(&self, _: &VaultPath) -> anyhow::Result<Vec<RemoteVersion>> {
        Ok(Vec::new())
    }

    fn read(&self, _: &VaultPath, _: u64) -> anyhow::Result<String> {
        Ok("old".to_owned())
    }

    fn deleted(&self) -> anyhow::Result<Vec<RemoteDeleted>> {
        let path = vault_path("Pay.md");
        Ok(vec![RemoteDeleted {
            path,
            deleted: None,
        }])
    }

    fn read_deleted(&self, _: &VaultPath) -> anyhow::Result<Vec<u8>> {
        Ok(b"old".to_vec())
    }

    fn erase(&self, file: &VaultPath) -> anyhow::Result<()> {
        ERASED.lock().unwrap().push(file.clone());
        Ok(())
    }
}

static ERASED: Mutex<Vec<VaultPath>> = Mutex::new(Vec::new());

#[gpui::test]
fn versions_on_the_server_go_only_after_a_question(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "A")], init, cx);
    cx.update(|cx| {
        cx.reset_prompt_builder();
        cx.set_global(RemoteHistory(|_, _| Some(Box::new(OnServer))));
    });
    show_deleted_notes(&window, cx);
    for (answer, erased) in [("Keep", vec![]), ("Delete", vec![vault_path("Pay.md")])] {
        window.click("deleted.delete", cx);
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        assert_eq!(*ERASED.lock().unwrap(), erased);
    }
    assert!(!window.shows("deleted.delete", cx));
}

#[gpui::test]
fn the_trash_is_emptied_only_after_a_question_with_the_number_of_files(cx: &mut TestAppContext) {
    let files = [("Old/a.md", "A"), ("Old/b.md", "B"), ("c.md", "C")];
    let window = TestWindow::new(&files, init, cx);
    let vault = vault(&window, cx);
    vault.delete(&vault_path("Old")).unwrap();
    vault.delete(&vault_path("c.md")).unwrap();
    for (answer, left) in [("Keep", 2), ("Delete", 0)] {
        run("vault.empty-deleted", &window, cx);
        let (question, _) = cx.pending_prompt().unwrap();
        assert_eq!(question, "Delete 3 files for good?");
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        assert_eq!(vault.trash().unwrap().len(), left);
    }
}

#[gpui::test]
fn a_restored_version_can_be_undone_and_keeps_the_text_it_replaced(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Plan.md", PLAN)], init, cx);
    window.open_note("Plan.md", cx);
    window.typed("Now. ", cx);
    window.save(cx);
    let typed = window.text(cx);
    assert_ne!(typed, PLAN);

    run("sync.show-version-history", &window, cx);
    window.click("history.restore", cx);
    assert!(!window.shows("note-history", cx));
    assert_eq!(window.text(cx), PLAN);
    assert_eq!(window.on_disk("Plan.md").as_deref(), Some(PLAN));
    let (vault, note) = (vault(&window, cx), vault_path("Plan.md"));
    let latest = vault.versions(&note).unwrap().remove(0);
    assert_eq!(vault.read_version(&note, &latest.id).unwrap(), typed);

    window.keys("secondary-z", cx);
    assert_eq!(window.text(cx), typed);
}
