use gpui::{Focusable, TestAppContext};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use ui::TreeEvent;
use workspace::FileTree;

use crate::common::{SETTINGS, books, draw, keys, names, page, run};

const ORDERED: &str = "  views:
    - id: table
      type: table
      name: Table
      order:
        - Ivanhoe
        - Emma
        - Dune
";

#[gpui::test]
fn removing_the_views_leaves_the_notes(cx: &mut TestAppContext) {
    let window = books("", cx);
    run("database.remove", &window, cx);
    cx.simulate_prompt_answer("Remove Views");
    draw(&window, cx);
    assert_eq!(window.on_disk(SETTINGS).unwrap().trim(), "about books");
    assert!(window.on_disk("Books/Dune.md").is_some());

    run("database.convert-folder", &window, cx);
    assert!(window.on_disk(SETTINGS).unwrap().contains("database"));
    assert_eq!(names(&window, cx), ["Dune", "Emma", "Ivanhoe"]);
}

#[gpui::test]
fn an_open_database_follows_its_folder(cx: &mut TestAppContext) {
    let window = books("", cx);
    window.write_outside("Home.md", "[[Books]]", cx);
    let shown = |window: &TestWindow, cx: &TestAppContext| {
        assert_eq!(names(window, cx), ["Dune", "Emma", "Ivanhoe"]);
        let page = page(window, cx).unwrap();
        page.read_with(cx, |page, cx| page.database().read(cx).note().to_string())
    };

    window.update(cx, |workspace, window, cx| {
        workspace
            .move_file(vault_path("Books"), vault_path("Novels"), window, cx)
            .detach();
    });
    cx.simulate_prompt_answer("Update Links");
    draw(&window, cx);
    assert_eq!(shown(&window, cx), "Novels/Novels.md");
    run("file.undo-rename", &window, cx);
    assert_eq!(shown(&window, cx), SETTINGS);

    // Another program does not rename the folder note.
    window.update(cx, |workspace, _, cx| {
        let vault = workspace.vault().clone();
        let (from, to) = (vault_path("Books"), vault_path("Shelf"));
        let moved = vault.update(cx, |vault, cx| vault.rename(from, to, cx));
        moved.detach();
    });
    draw(&window, cx);
    assert_eq!(shown(&window, cx), "Shelf/Books.md");
}

#[gpui::test]
fn a_renamed_row_keeps_its_place_while_its_database_is_closed(cx: &mut TestAppContext) {
    let window = books(ORDERED, cx);
    assert_eq!(names(&window, cx), ["Ivanhoe", "Emma", "Dune"]);
    run("file.close-tab", &window, cx);
    window.open_note("Books/Dune.md", cx);
    assert!(page(&window, cx).is_none());

    window.update(cx, |workspace, window, cx| {
        let (from, to) = (
            vault_path("Books/Ivanhoe.md"),
            vault_path("Books/Waverley.md"),
        );
        workspace.move_file(from, to, window, cx).detach();
    });
    cx.run_until_parked();
    let renamed = ORDERED.replace("Ivanhoe", "Waverley");
    let settings = window.on_disk(SETTINGS).unwrap();
    assert!(settings.contains(&renamed), "{settings}");

    // The computer where a synced row got its name has changed the order too.
    let vault = window
        .vault(cx)
        .read_with(cx, |vault, _| vault.vault().clone());
    let (from, to) = (
        vault_path("Books/Emma.md"),
        vault_path("Books/Persuasion.md"),
    );
    vault.rename(&from, &to).unwrap();
    cx.run_until_parked();
    assert_eq!(window.on_disk(SETTINGS).unwrap(), settings);
}

fn focus_files(window: &TestWindow, cx: &mut TestAppContext) {
    window.update(cx, |workspace, window, cx| {
        let files = workspace.panel::<FileTree>().unwrap();
        window.focus(&files.focus_handle(cx), cx);
    });
}

#[gpui::test]
fn a_database_is_one_item_in_the_files(cx: &mut TestAppContext) {
    let window = books("", cx);
    let tree = |cx: &TestAppContext| {
        let workspace = window.workspace(cx);
        workspace.read_with(cx, |workspace, cx| {
            let files = workspace.panel::<FileTree>().unwrap();
            files.read(cx).tree().clone()
        })
    };
    let row = |cx: &mut TestAppContext| {
        tree(cx).read_with(cx, |tree, _| tree.cursor().unwrap().id.to_string())
    };
    let emit = |event: TreeEvent, cx: &mut TestAppContext| {
        tree(cx).update(cx, |_, cx| cx.emit(event));
        draw(&window, cx);
    };

    assert_eq!(row(cx), "Books");
    window.open_note("Books/Dune.md", cx);
    assert!(page(&window, cx).is_none());
    assert_eq!(row(cx), "Books");
    let (id, in_new_tab) = ("Books".into(), false);
    emit(TreeEvent::Open { id, in_new_tab }, cx);
    assert_eq!(names(&window, cx), ["Dune", "Emma", "Ivanhoe"]);

    for id in ["Books", "Books/Old"] {
        let (id, is_expanded) = (id.into(), true);
        emit(TreeEvent::Toggle { id, is_expanded }, cx);
    }
    focus_files(&window, cx);
    let mut rows = vec![row(cx)];
    for _ in 0..3 {
        keys("down", &window, cx);
        rows.push(row(cx));
    }
    let last = "Books/Old/Iliad.md";
    assert_eq!(rows, ["Books", "Books/Old", last, last]);
}

#[gpui::test]
fn a_database_is_renamed_and_deleted_whole_from_the_files(cx: &mut TestAppContext) {
    let window = books("", cx);
    focus_files(&window, cx);
    run("file-explorer.rename", &window, cx);
    window.typed("Novels", cx);
    keys("enter", &window, cx);
    assert_eq!(window.on_disk(SETTINGS), None);
    assert!(window.on_disk("Novels/Novels.md").is_some());
    assert!(window.on_disk("Novels/Dune.md").is_some());
    assert_eq!(names(&window, cx), ["Dune", "Emma", "Ivanhoe"]);

    focus_files(&window, cx);
    run("file-explorer.delete", &window, cx);
    assert_eq!(window.on_disk("Novels/Novels.md"), None);
    assert_eq!(window.on_disk("Novels/Dune.md"), None);
    window.click("toast.action", cx);
    assert!(window.on_disk("Novels/Novels.md").is_some());
    assert!(window.on_disk("Novels/Dune.md").is_some());
}
