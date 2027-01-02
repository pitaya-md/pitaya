//! Files and folders that a command line names.

use std::{fs, os::unix::fs::symlink, path::PathBuf};

use gpui::TestAppContext;
use markdown_ui::{LinkTarget, OpenLink};
use pretty_assertions::assert_eq;
use workspace::{
    SAVE_DELAY,
    actions::{AddToVault, CloseVault},
    open_from_outside, open_vault,
};

use crate::support::TestWindow;

fn open(paths: &[PathBuf], cx: &mut TestAppContext) {
    let paths = paths.to_vec();
    cx.update(|cx| open_from_outside(paths, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_file_opens_in_the_window_of_the_nearest_vault(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", ""), ("sub/b.md", ""), ("c.zip", "")], cx);
    let root = window.folder.path();
    let elsewhere = tempfile::tempdir().unwrap();
    let link = elsewhere.path().join("link");
    symlink(root, &link).unwrap();
    let files = [root.join("a.md"), link.join("x/../sub/b.md")];
    fs::create_dir(root.join("x")).unwrap();
    open(&files, cx);
    assert_eq!(window.tabs(cx), [["a.md", "sub/b.md*"]]);
    open(&[root.join("c.zip")], cx);
    assert_eq!(window.tabs(cx), [["a.md", "sub/b.md*"]]);
    assert_eq!(cx.windows().len(), 1);

    fs::create_dir(root.join("sub/.pitaya")).unwrap();
    let info = root.join(".pitaya/vault.json");
    let inner = fs::read_to_string(info)
        .unwrap()
        .replacen("\"id\": \"", "\"id\": \"0", 1);
    fs::write(root.join("sub/.pitaya/vault.json"), inner).unwrap();
    open(&[root.join("sub/b.md")], cx);
    assert_eq!(cx.windows().len(), 2, "the inner vault has its own window");
}

#[gpui::test]
fn a_folder_becomes_a_vault_only_when_the_user_says_so(cx: &mut TestAppContext) {
    let _window = TestWindow::new(&[], cx);
    cx.update(|cx| cx.reset_prompt_builder());
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("scan.pdf");
    open(&[file.clone(), file.with_extension("png")], cx);
    cx.simulate_prompt_answer("OK");
    cx.run_until_parked();
    cx.simulate_prompt_answer("OK");
    cx.run_until_parked();
    assert!(!file.exists());

    fs::write(&file, "text").unwrap();
    open(std::slice::from_ref(&file), cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!folder.path().join(".pitaya").exists());
    assert_eq!(cx.windows().len(), 1);

    open(&[file], cx);
    cx.simulate_prompt_answer("Open Folder as Vault");
    cx.run_until_parked();
    assert!(folder.path().join(".pitaya/vault.json").exists());
    assert_eq!(cx.windows().len(), 2);
}

fn shown(window: &TestWindow, cx: &TestAppContext) -> String {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let pane = workspace.pane().read(cx);
        let title = pane.active_item().map(|item| item.title(cx));
        title.unwrap_or_default().to_string()
    })
}

#[gpui::test]
fn a_text_of_no_vault_shows_over_the_vault_only_for_now(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", ""), ("note.md", "of the vault")], cx);
    window.open_note("a.md", cx);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("note.markdown");
    fs::write(&file, "one").unwrap();
    symlink(&file, folder.path().join("link.md")).unwrap();
    open(std::slice::from_ref(&file), cx);
    open(&[folder.path().join("link.md"), file.clone()], cx);
    assert_eq!(shown(&window, cx), "note.markdown");
    let count = |cx: &TestAppContext| {
        let workspace = window.workspace(cx);
        workspace.read_with(cx, |it, cx| it.pane().read(cx).tab_ids().count())
    };
    assert_eq!((count(cx), cx.windows().len()), (2, 1));

    window.typed("My ", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&file).unwrap(), "My one");
    let workspace = window.workspace(cx);
    workspace.read_with(cx, |workspace, cx| {
        let panes = workspace.session(cx).panes;
        let tabs: Vec<_> = panes.values().flat_map(|pane| &pane.tabs).collect();
        assert!(matches!(&tabs[..], [tab] if tab.title == "a"));
    });

    window.act(AddToVault, cx);
    assert_eq!(window.tabs(cx), [["a.md", "note 2.md*"]]);
    assert_eq!(window.on_disk("note 2.md").as_deref(), Some("My one"));
    assert_eq!(window.on_disk("note.md").as_deref(), Some("of the vault"));
    assert!(file.exists() && !folder.path().join(".pitaya").exists());
}

#[gpui::test]
fn links_of_such_a_text_stay_near_it(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("b.md", "of the vault")], cx);
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in [("a.md", ""), ("b.md", ""), ("sub/c.md", "# One\n\n# Two\n")] {
        fs::create_dir_all(folder.path().join("sub")).unwrap();
        fs::write(folder.path().join(name), text).unwrap();
    }
    let follow = |target: LinkTarget, cx: &mut TestAppContext| {
        open(&[folder.path().join("a.md")], cx);
        let opening = window.vault(cx).update(cx, |vault, cx| {
            vault.open_outside(folder.path().join("a.md"), cx)
        });
        cx.run_until_parked();
        let opened = cx.foreground_executor().block_test(opening).ok().unwrap();
        let link = OpenLink {
            target,
            in_new_tab: false,
        };
        window.update(cx, |workspace, window, cx| {
            workspace.open_link_of(&opened.document, link, window, cx);
        });
        shown(&window, cx)
    };
    let to = |address: &str| LinkTarget::Destination(address.to_owned());
    let named = |name: &str| LinkTarget::Note {
        name: name.to_owned(),
        subpath: None,
    };
    assert_eq!(follow(to("sub/c.md#two"), cx), "c");
    assert_eq!(follow(named("b"), cx), "b");
    assert_eq!(
        window.tabs(cx),
        [Vec::<String>::new()],
        "no note of the vault"
    );
    assert_eq!(follow(named("c"), cx), "a");
    assert_eq!(follow(named("sub/c"), cx), "a");
    let whole = folder.path().join("b.md");
    assert_eq!(follow(to(whole.to_str().unwrap()), cx), "a");
}

#[gpui::test]
fn a_text_waits_for_a_vault(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], cx);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("note.md");
    fs::write(&file, "one").unwrap();
    window.act(CloseVault, cx);
    open(std::slice::from_ref(&file), cx);
    assert_eq!(shown(&window, cx), "note", "the latest vault opened for it");

    window.act(CloseVault, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    fs::remove_dir_all(window.folder.path()).unwrap();
    open(&[file], cx);
    cx.simulate_prompt_answer("OK");
    cx.run_until_parked();
    let other = tempfile::tempdir().unwrap();
    let root = other.path().to_owned();
    cx.update(|cx| open_vault(root, None, cx));
    cx.run_until_parked();
    assert_eq!(shown(&window, cx), "note");
    assert_eq!(cx.windows().len(), 1);
}
