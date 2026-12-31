//! Files and folders that a command line names.

use std::{fs, os::unix::fs::symlink, path::PathBuf};

use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use workspace::open_from_outside;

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
    let file = folder.path().join("note.md");
    open(&[file.clone(), file.with_extension("txt")], cx);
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
