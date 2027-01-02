use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use editor::actions::{Paste, Undo};
use gpui::{
    AppContext as _, ClipboardItem, Keystroke, Modifiers, OperatingSystem, PlatformInfo,
    TestAppContext, VisualTestContext,
};
use pretty_assertions::assert_eq;
use ui::TreeEvent;
use vault::Vault;
use workspace::{
    AppStore, FileTree, Problem, RETRY_DELAY, SAVE_DELAY, Shell, actions::*, is_quitting,
};

use crate::support::{TestWindow, text, vault_path};

const NOTES: &[(&str, &str)] = &[("a.md", "first"), ("b.md", "second"), ("sub/c.md", "third")];

fn set_mode(window: &TestWindow, path: &str, mode: u32) {
    let location = window.folder.path().join(path);
    fs::set_permissions(location, fs::Permissions::from_mode(mode)).unwrap();
}

#[gpui::test]
fn the_same_note_in_two_panes_is_one_text(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    let left = window.document(cx);
    window.act(SplitRight, cx);
    assert_eq!(window.tabs(cx), [["a.md*"], ["a.md*"]]);
    window.typed("typed ", cx);
    assert_eq!(left, window.document(cx));
    assert_eq!(text(&left, cx), "typed first");
}

#[gpui::test]
fn what_is_typed_right_after_a_split_reaches_the_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.act_and_type(SplitRight, "n e w", cx);
    assert_eq!(window.tabs(cx), [["a.md*"], ["a.md*"]]);
    assert_eq!(text(&window.document(cx), cx), "newfirst");
}

#[gpui::test]
fn a_closed_tab_is_saved_first_and_can_come_back(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    window.keys("secondary-w", cx);
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
    assert_eq!(window.tabs(cx), [Vec::<String>::new()]);
    window.keys("secondary-shift-t", cx);
    assert_eq!(window.tabs(cx), [["a.md*"]]);
    window.keys("secondary-9", cx);
    assert_eq!(window.tabs(cx), [["a.md*"]], "there is no ninth tab");
    window.typed("again ", cx);
    assert_eq!(text(&window.document(cx), cx), "typed again first");
}

#[gpui::test]
fn a_tab_with_text_that_cannot_be_saved_stays_until_the_user_decides(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    set_mode(&window, "a.md", 0o444);
    window.typed("typed ", cx);

    window.act(CloseTab, cx);
    cx.simulate_prompt_answer("Keep Open");
    cx.run_until_parked();
    assert_eq!(window.tabs(cx), [["a.md*"]]);
    let document = window.document(cx);
    assert_eq!(text(&document, cx), "typed first");
    let problem = document.read_with(cx, |document, _| document.problem().cloned());
    assert!(matches!(problem, Some(Problem::Failed(_))));
    drop(document);

    window.act(CloseTab, cx);
    cx.simulate_prompt_answer("Close and Keep Draft");
    cx.run_until_parked();
    assert_eq!(window.tabs(cx), [Vec::<String>::new()]);
    let vault = window.update(cx, |workspace, _, cx| {
        workspace.vault().read(cx).vault().clone()
    });
    let drafts = vault.recovered().unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(vault.read_recovered(&drafts[0].id).unwrap(), b"typed first");
}

#[gpui::test]
fn text_that_a_vault_cannot_take_goes_back_when_it_opens_again(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    window.open_note("a.md", cx);
    let refusing = ["a.md", ".pitaya", ""];
    for path in refusing {
        set_mode(&window, path, 0o555);
    }
    window.typed("typed ", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    window.close(cx);
    cx.simulate_prompt_answer("Close and Keep Text");
    cx.run_until_parked();
    assert!(!window.is_open(cx));
    assert_eq!(window.on_disk("a.md").unwrap(), "first");

    for path in refusing {
        set_mode(&window, path, 0o755);
    }
    TestWindow::open(window.folder.path(), cx);
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
}

#[gpui::test]
fn an_app_that_stays_can_open_things_again(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    window.open_note("a.md", cx);
    set_mode(&window, "a.md", 0o444);
    window.typed("typed ", cx);
    window.act(Quit, cx);
    assert!(cx.update(|cx| is_quitting(cx)));
    cx.simulate_prompt_answer("Keep Open");
    cx.run_until_parked();
    assert!(!cx.update(|cx| is_quitting(cx)));
}

#[gpui::test]
fn a_window_closes_only_after_its_text_is_safe(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    set_mode(&window, "a.md", 0o444);
    window.close(cx);
    assert!(window.is_open(cx));
    cx.simulate_prompt_answer("Keep Open");
    cx.run_until_parked();
    assert!(window.is_open(cx));

    set_mode(&window, "a.md", 0o644);
    window.close(cx);
    assert!(!window.is_open(cx));
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
}

#[gpui::test]
fn the_last_window_saves_and_ends_the_app_where_no_app_lives_without_windows(
    cx: &mut TestAppContext,
) {
    let here = cx.update(|cx| cx.platform_info());
    let os = OperatingSystem::Linux;
    cx.set_platform_info(PlatformInfo { os, ..here });
    let window = TestWindow::new(NOTES, cx);
    cx.update(|cx| Shell::open_window(None, None, cx));
    cx.run_until_parked();
    let shells = cx.windows();
    let other = shells.iter().find(|shell| **shell != window.shell.into());
    cx.dispatch_action(*other.unwrap(), CloseWindow);
    cx.run_until_parked();
    assert_eq!(cx.windows(), [window.shell.into()]);

    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    window.act(CloseWindow, cx);
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
    // The window goes with the app, after everything in it has written its last changes.
    assert!(window.is_open(cx));
    let stored = window.data.path().join("state.json");
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(stored).unwrap()).unwrap();
    assert_eq!(stored["windows"].as_array().unwrap().len(), 1);
}

#[gpui::test]
fn text_is_saved_when_the_window_loses_the_focus(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    assert_eq!(window.on_disk("a.md").unwrap(), "first");
    let mut visual = gpui::VisualTestContext::from_window(window.shell.into(), cx);
    visual.deactivate_window();
    cx.run_until_parked();
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
}

#[gpui::test]
fn text_survives_when_the_system_ends_the_app(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    cx.quit();
    cx.run_until_parked();
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
    let stored = fs::read_to_string(window.data.path().join("state.json")).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored["windows"].as_array().unwrap().len(), 1);
}

#[gpui::test]
fn a_restart_brings_back_panes_tabs_and_places(cx: &mut TestAppContext) {
    let long: String = (0..400).map(|line| format!("line {line}\n")).collect();
    let mut window = TestWindow::new(&[("a.md", "first"), ("long.md", &long)], cx);
    window.open_note("a.md", cx);
    window.open_note("long.md", cx);
    window.keys("cmd-down up up", cx);
    window.act(SplitDown, cx);
    window.open_note("a.md", cx);
    window.act(ToggleSidebar, cx);
    let before = window.update(cx, |workspace, _, cx| workspace.session(cx));
    window.close(cx);
    assert!(!window.is_open(cx));
    assert_eq!(before.panes.len(), 2);

    window.reopen(cx);
    let after = window.update(cx, |workspace, _, cx| workspace.session(cx));
    assert_eq!(after, before);
    assert_eq!(
        window.tabs(cx),
        [vec!["a.md", "long.md*"], vec!["long.md", "a.md*"]]
    );
}

#[gpui::test]
fn a_pinned_tab_stays_when_tabs_close_and_after_a_restart(cx: &mut TestAppContext) {
    let mut window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.act(TogglePinnedTab, cx);
    window.act(CloseTab, cx);
    window.open_note("b.md", cx);
    window.open_note("sub/c.md", cx);
    window.typed("typed ", cx);
    window.open_note("b.md", cx);
    window.act(CloseTabsToRight, cx);
    assert_eq!(window.tabs(cx), [["a.md", "b.md*"]]);
    assert_eq!(window.on_disk("sub/c.md").unwrap(), "typed third");

    window.close(cx);
    window.reopen(cx);
    window.open_note("sub/c.md", cx);
    window.act(CloseOtherTabs, cx);
    assert_eq!(window.tabs(cx), [["a.md", "sub/c.md*"]]);
    window.open_note("a.md", cx);
    window.act(TogglePinnedTab, cx);
    window.act(CloseTab, cx);
    assert_eq!(window.tabs(cx), [["sub/c.md*"]]);
}

#[gpui::test]
fn the_session_of_the_other_apps_is_understood_and_kept(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let session = format!(
        r#"{{"panes":{{"root":{{"id":"root","tabs":[
            {{"id":"1","tabType":"file","fileKind":"markdown","filePath":"{0}/a.md","viewId":null,"viewState":null,"title":"a","isPinned":true,"isDirty":false,"isEphemeral":false,"lastAccessed":5,"isSuspended":false,"later":1}},
            {{"id":"2","tabType":"view","fileKind":null,"filePath":"","viewId":"graph","viewState":{{"zoom":2}},"title":"Graph","isPinned":false,"isDirty":false,"isEphemeral":false,"lastAccessed":5,"isSuspended":false}}],
            "activeTabId":"1"}}}},
            "splitTree":{{"type":"leaf","id":"root"}},"activePaneId":"root",
            "rightSidebar":{{"collapsed":true,"panel":"outline"}},"quickFinderPreview":true}}"#,
        root.display()
    );
    let mut window = TestWindow::new(NOTES, cx);
    window.close(cx);
    let file = window.folder.path().join(".pitaya/workspace.json");
    let moved = session.replace(
        &root.display().to_string(),
        &window
            .folder
            .path()
            .canonicalize()
            .unwrap()
            .display()
            .to_string(),
    );
    fs::write(&file, moved).unwrap();
    window.reopen(cx);
    assert_eq!(window.tabs(cx), [["a.md*"]]);
    window.open_note("b.md", cx);
    window.close(cx);

    let stored: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(stored["rightSidebar"]["panel"], "outline");
    assert_eq!(stored["quickFinderPreview"], true);
    let tabs = stored["panes"]["root"]["tabs"].as_array().unwrap();
    let ids: Vec<_> = tabs.iter().map(|tab| tab["viewId"].as_str()).collect();
    assert_eq!(ids, [None, None, Some("graph")]);
    assert_eq!(tabs[2]["viewState"]["zoom"], 2);
    assert_eq!(tabs[0]["isPinned"], true);
}

#[gpui::test]
fn a_rename_and_a_move_to_the_trash_reach_the_tabs(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("sub/c.md", cx);
    window.typed("typed ", cx);
    window.keys("f2", cx);
    window.typed("renamed", cx);
    window.keys("enter", cx);
    assert_eq!(window.tabs(cx), [["sub/renamed.md*"]]);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(window.on_disk("sub/renamed.md").unwrap(), "typed third");
    assert_eq!(window.on_disk("sub/c.md"), None);

    window.act(MoveToTrash, cx);
    assert_eq!(window.tabs(cx), [Vec::<String>::new()]);
    assert_eq!(window.on_disk("sub/renamed.md"), None);
}

#[gpui::test]
fn after_a_folder_is_renamed_the_next_command_is_about_the_same_folder(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("first/a.md", "a"), ("second/b.md", "b")], cx);
    window.open_note("first/a.md", cx);
    window.act(FocusSidebar, cx);
    window.keys("up f2", cx);
    window.typed("third", cx);
    window.keys("enter", cx);
    assert_eq!(window.on_disk("third/a.md").unwrap(), "a");

    window.act(MoveToTrash, cx);
    assert_eq!(window.on_disk("third/a.md"), None);
    assert_eq!(window.on_disk("second/b.md").unwrap(), "b");
}

#[gpui::test]
fn after_a_folder_goes_away_the_next_command_takes_no_other(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("first/a.md", "a"), ("second/b.md", "b")], cx);
    window.act(FocusSidebar, cx);
    window.keys("down", cx);
    std::fs::remove_dir_all(window.folder.path().join("first")).unwrap();
    window.write_outside("third.md", "c", cx);
    window.act(MoveToTrash, cx);
    assert_eq!(window.on_disk("second/b.md").unwrap(), "b");

    window.keys("down", cx);
    window.act(MoveToTrash, cx);
    assert_eq!(window.on_disk("second/b.md"), None);
}

#[gpui::test]
fn quitting_waits_for_every_note_and_its_title(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    window.click("note-title", cx);
    window.typed(" two", cx);
    window.act(Quit, cx);
    assert_eq!(window.on_disk("a two.md").unwrap(), "typed first");
    assert_eq!(window.on_disk("a.md"), None);
}

#[gpui::test]
fn recovered_texts_come_back_as_notes_or_go_after_a_question(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let vault = window.update(cx, |workspace, _, cx| {
        workspace.vault().read(cx).vault().clone()
    });
    vault
        .keep_draft(&vault_path("a.md"), None, "draft of a")
        .unwrap();
    window.act(ShowRecoveredTexts, cx);
    window.click("restore-0", cx);
    let restored = window.document(cx);
    assert_eq!(text(&restored, cx), "draft of a");
    assert_eq!(window.on_disk("a.md").unwrap(), "first");
    let path = restored.read_with(cx, |document, _| document.path().clone());
    assert_ne!(path, vault_path("a.md"));
    assert_eq!(window.on_disk(path.as_str()).unwrap(), "draft of a");
    assert_eq!(vault.recovered().unwrap().len(), 0);

    vault
        .keep_draft(&vault_path("b.md"), None, "draft of b")
        .unwrap();
    window.act(ShowRecoveredTexts, cx);
    for (answer, left) in [("Keep", 1), ("Delete", 0)] {
        window.click("delete-0", cx);
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        assert_eq!(vault.recovered().unwrap().len(), left);
    }
    assert_eq!(window.on_disk("b.md").unwrap(), "second");
}

#[gpui::test]
fn a_file_dragged_to_a_folder_takes_its_unsaved_text_along(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    window.update(cx, |workspace, _, cx| {
        let tree = workspace
            .panel::<FileTree>()
            .unwrap()
            .read(cx)
            .tree()
            .clone();
        tree.update(cx, |_, cx| {
            cx.emit(TreeEvent::Move {
                ids: vec!["a.md".into()],
                to: Some("sub".into()),
            });
        });
    });
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(window.tabs(cx), [["sub/a.md*"]]);
    assert_eq!(window.on_disk("sub/a.md").unwrap(), "typed first");
    assert_eq!(window.on_disk("a.md"), None);
}

#[gpui::test]
fn several_files_move_and_come_back_with_the_keyboard(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let there = |paths: &[&str]| {
        let all = ["a.md", "b.md", "sub/a.md", "sub/b.md", "sub/c.md"];
        let found = all.iter().filter(|path| window.on_disk(path).is_some());
        assert_eq!(found.copied().collect::<Vec<_>>(), paths);
    };
    window.act(FocusSidebar, cx);
    window.keys("a shift-down secondary-backspace", cx);
    there(&["sub/c.md"]);
    window.keys("secondary-z", cx);
    there(&["a.md", "b.md", "sub/c.md"]);

    window.keys("b shift-up secondary-x s secondary-v", cx);
    there(&["sub/a.md", "sub/b.md", "sub/c.md"]);
    window.keys("secondary-z", cx);
    there(&["a.md", "b.md", "sub/c.md"]);
    window.keys("secondary-z", cx);
    there(&["a.md", "b.md", "sub/c.md"]);

    window.keys("home right secondary-a escape end shift-home", cx);
    window.keys("secondary-backspace", cx);
    there(&[]);
    window.keys("secondary-z", cx);
    there(&["a.md", "b.md", "sub/c.md"]);
}

#[gpui::test]
fn a_file_that_does_not_come_back_leaves_the_others_to(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.act(FocusSidebar, cx);
    window.keys("a shift-down secondary-backspace", cx);
    assert_eq!(window.on_disk("b.md"), None);
    let vault = window.update(cx, |workspace, _, cx| {
        workspace.vault().read(cx).vault().clone()
    });
    let trashed = vault.trash().unwrap();
    let first = trashed.iter().find(|item| item.path == vault_path("a.md"));
    vault.restore(&first.unwrap().id).unwrap();
    window.keys("secondary-z", cx);
    assert_eq!(window.on_disk("b.md").unwrap(), "second");
}

#[gpui::test]
fn a_note_of_the_sidebar_takes_the_active_tab(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let open = |id: &str, in_new_tab: bool, cx: &mut TestAppContext| {
        window.update(cx, |workspace, _, cx| {
            let files = workspace.panel::<FileTree>().unwrap();
            let tree = files.read(cx).tree().clone();
            let id = id.to_owned().into();
            tree.update(cx, |_, cx| cx.emit(TreeEvent::Open { id, in_new_tab }));
        });
        cx.run_until_parked();
    };
    open("a.md", false, cx);
    window.typed("typed ", cx);
    open("b.md", false, cx);
    assert_eq!(window.tabs(cx), [["b.md*"]]);
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
    window.act(GoBack, cx);
    assert_eq!(window.tabs(cx), [["a.md*"]]);

    open("b.md", true, cx);
    open("a.md", false, cx);
    assert_eq!(window.tabs(cx), [["a.md*", "b.md"]]);
    window.act(TogglePinnedTab, cx);
    open("sub/c.md", false, cx);
    assert_eq!(window.tabs(cx), [["a.md", "sub/c.md*", "b.md"]]);
}

#[gpui::test]
fn a_key_never_reaches_the_note_that_a_tab_leaves(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    let workspace = window.workspace(cx);
    cx.update_window(window.shell.into(), |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_from_sidebar(vault_path("b.md"), false, window, cx);
        });
    })
    .unwrap();
    let is_loading = |cx: &mut TestAppContext| {
        workspace.read_with(cx, |workspace, cx| workspace.pane().read(cx).is_loading())
    };
    while !is_loading(cx) {
        assert!(cx.executor().tick());
    }
    cx.update_window(window.shell.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_keystroke(Keystroke::parse("x").unwrap(), cx);
    })
    .unwrap();
    window.act(Save, cx);
    assert_eq!(window.tabs(cx), [["b.md*"]]);
    assert_eq!(window.on_disk("a.md").unwrap(), "first");
}

#[gpui::test]
fn a_changed_setting_keeps_the_fields_of_other_apps(cx: &mut TestAppContext) {
    let settings = r#"{"theme":"mine","appearance":{"colorscheme":"light","accent":"red"}}"#;
    let window = TestWindow::new(&[(".pitaya/app.json", settings)], cx);
    window.act(UseDarkAppearance, cx);
    let stored = window.on_disk(".pitaya/app.json").unwrap();
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let expected = serde_json::json!({
        "theme": "mine",
        "appearance": { "colorscheme": "dark", "accent": "red" },
    });
    assert_eq!(stored, expected);
}

#[gpui::test]
fn another_title_renames_the_note_and_escape_does_not(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("sub/c.md", cx);
    window.click("note-title", cx);
    window.typed("never", cx);
    window.keys("escape", cx);
    window.typed("text ", cx);
    assert_eq!(window.tabs(cx), [["sub/c.md*"]]);

    window.click("note-title", cx);
    window.typed(" two", cx);
    window.keys("enter", cx);
    window.typed("more ", cx);
    assert_eq!(window.tabs(cx), [["sub/c two.md*"]]);
    assert_eq!(text(&window.document(cx), cx), "text more third");
}

#[gpui::test]
fn a_title_that_is_being_typed_stays_out_of_the_text_and_is_not_lost(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a .md", "first"), ("b.md", "second")], cx);
    window.open_note("a .md", cx);
    window.click("note-title", cx);
    window.keys("down", cx);
    assert_eq!(window.tabs(cx), [["a .md*"]]);

    window.keys("up", cx);
    cx.write_to_clipboard(ClipboardItem::new_string("x".to_owned()));
    window.act(Paste, cx);
    window.keys("secondary-b secondary-i", cx);
    window.act(Undo, cx);
    window.act(Paste, cx);
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    visual.deactivate_window();
    window.update(cx, |workspace, window, cx| {
        let (from, to) = (vault_path("a .md"), vault_path("from sync.md"));
        workspace.move_file(from, to, window, cx).detach();
    });
    cx.run_until_parked();
    assert_eq!(window.tabs(cx), [["from sync.md*"]]);

    visual.update(|window, _| window.activate_window());
    cx.run_until_parked();
    window.keys("enter", cx);
    assert_eq!(window.tabs(cx), [["a x.md*"]]);
    assert_eq!(text(&window.document(cx), cx), "first");
}

#[gpui::test]
fn only_the_same_vault_takes_the_place_of_a_moved_one(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    let folders = tempfile::tempdir().unwrap();
    let folders = folders.path().canonicalize().unwrap();
    let [notes, other, moved] = ["Notes", "Other", "Moved"].map(|name| folders.join(name));
    for vault in [&notes, &other] {
        fs::create_dir(vault).unwrap();
        let shell = TestWindow::open(vault, cx);
        cx.dispatch_action(shell.into(), CloseWindow);
        cx.run_until_parked();
    }
    let open = TestWindow::open(&notes, cx);
    fs::rename(&notes, &moved).unwrap();
    let paths = |cx: &TestAppContext| {
        cx.read(|cx| {
            let vaults = AppStore::state(cx).vaults.iter();
            vaults.map(|vault| vault.path.clone()).collect::<Vec<_>>()
        })
    };
    assert!(paths(cx).contains(&notes));

    let settings = window.settings("Vaults", cx);
    click(settings, "vaults.open-Notes");
    assert!(!settings.did_prompt_for_paths(), "its window is still open");
    TestAppContext::dispatch_action(settings, open.into(), CloseWindow);
    settings.run_until_parked();
    settings.update(|window, _| window.activate_window());
    for wrong in [&other, &folders] {
        click(settings, "vaults.open-Notes");
        settings.simulate_path_prompt_response(|_| Some(vec![wrong.clone()]));
        settings.run_until_parked();
        assert!(paths(settings).contains(&notes));
    }
    click(settings, "vaults.open-Notes");
    settings.simulate_path_prompt_response(|_| Some(vec![moved.clone()]));
    settings.run_until_parked();
    let now = paths(settings);
    assert!(now.contains(&moved) && now.contains(&other) && !now.contains(&notes));
}

#[gpui::test]
fn what_is_written_after_the_vault_moved_goes_with_it(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], cx);
    cx.update(|cx| cx.reset_prompt_builder());
    let folders = tempfile::tempdir().unwrap();
    let folders = folders.path().canonicalize().unwrap();
    let [notes, other, moved] = ["Notes", "Other", "Moved"].map(|name| folders.join(name));
    for vault in [&notes, &other] {
        fs::create_dir(vault).unwrap();
        for (path, text) in [("a.md", "first"), ("b.md", "second")] {
            fs::write(vault.join(path), text).unwrap();
        }
        let shell = TestWindow::open(vault, cx);
        cx.dispatch_action(shell.into(), CloseWindow);
        cx.run_until_parked();
    }
    let window = TestWindow {
        shell: TestWindow::open(&notes, cx),
        ..window
    };
    let read = |vault: &Path, path: &str| fs::read_to_string(vault.join(path)).unwrap();
    window.open_note("a.md", cx);
    window.typed("typed ", cx);
    cx.executor().advance_clock(RETRY_DELAY);
    cx.run_until_parked();
    fs::rename(&notes, &moved).unwrap();
    window.typed("later ", cx);
    window.open_note("b.md", cx);
    window.act(NewNote, cx);
    cx.executor().advance_clock(RETRY_DELAY);
    cx.run_until_parked();
    assert!(!notes.exists());

    window.open_note("a.md", cx);
    window.act(LocateVault, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    cx.run_until_parked();
    assert_eq!(text(&window.document(cx), cx), "typed later first");

    window.act(LocateVault, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![moved.clone()]));
    cx.run_until_parked();
    cx.executor().advance_clock(RETRY_DELAY);
    cx.run_until_parked();
    assert_eq!(read(&moved, "a.md"), "typed later first");
    assert_eq!(window.tabs(cx), [["a.md*"]]);
    assert_eq!(text(&window.document(cx), cx), "typed later first");
    window.typed("again ", cx);
    window.act(Save, cx);
    assert!(read(&moved, "a.md").contains("again "));

    fs::rename(&moved, &notes).unwrap();
    window.typed("last ", cx);
    let typed = text(&window.document(cx), cx);
    window.act(CloseWindow, cx);
    cx.simulate_prompt_answer("Close and Keep Text");
    cx.run_until_parked();
    fs::write(notes.join("a.md"), "changed by another program").unwrap();
    TestWindow::open(&notes, cx);
    let (vault, _events) = Vault::open_guest(&notes).unwrap();
    let kept = vault.recovered().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(vault.read_recovered(&kept[0].id).unwrap(), typed.as_bytes());
    assert_eq!(read(&notes, "a.md"), "changed by another program");
}

#[gpui::test]
fn a_vault_that_comes_back_saves_what_was_written_meanwhile(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    let root = window.folder.path();
    let away = root.with_extension("away");
    fs::rename(root, &away).unwrap();
    window.typed("typed ", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert!(!root.exists());
    let unsaved = window.data.path().join("unsaved");
    let held = || {
        let vaults = fs::read_dir(&unsaved).unwrap().flatten();
        let texts = vaults.flat_map(|vault| fs::read_dir(vault.path()).unwrap());
        texts.count()
    };
    assert_eq!(held(), 1);
    fs::rename(&away, root).unwrap();
    cx.executor().advance_clock(RETRY_DELAY);
    cx.run_until_parked();
    assert_eq!(window.on_disk("a.md").unwrap(), "typed first");
    assert_eq!(held(), 0);
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let place = cx.debug_bounds(name).unwrap().center();
    cx.simulate_click(place, Modifiers::none());
    cx.run_until_parked();
}
