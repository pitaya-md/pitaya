//! A window on a vault in a temporary folder, for the tests of crates that add to the workspace.

#![allow(clippy::unwrap_used, reason = "only tests use this crate")]

use std::{fs, path::Path};

use gpui::{
    Action, App, AppContext, Context, Entity, KeyUpEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext, Window, WindowHandle,
};
use serde_json::Value;
use tempfile::TempDir;
use vault::VaultPath;
use workspace::{AppStore, Document, OpenVault, Shell, Workspace};

pub struct TestWindow {
    pub folder: TempDir,
    pub shell: WindowHandle<Shell>,
    /// Where the app keeps its own state.
    pub data: TempDir,
}

pub fn vault_path(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

impl TestWindow {
    /// `init` adds what the test is about to the app before the window opens.
    pub fn new(
        files: &[(&str, &str)],
        init: impl FnOnce(&mut App),
        cx: &mut TestAppContext,
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            write(folder.path(), path, text);
        }
        Self::open(folder, init, cx)
    }

    pub fn open(folder: TempDir, init: impl FnOnce(&mut App), cx: &mut TestAppContext) -> Self {
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            ui::init(cx);
            workspace::init(AppStore::load(data.path().join("state.json")), cx);
            init(cx);
            cx.set_reduce_motion(true);
        });
        let root = folder.path().canonicalize().unwrap();
        let shell = cx.add_window(|window, cx| {
            let mut shell = Shell::new(window, cx);
            shell.open(root, window, cx);
            shell
        });
        cx.update_window(shell.into(), |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        Self {
            folder,
            shell,
            data,
        }
    }

    pub fn workspace(&self, cx: &TestAppContext) -> Entity<Workspace> {
        self.shell
            .read_with(cx, |shell, _| shell.workspace().unwrap().clone())
            .unwrap()
    }

    pub fn vault(&self, cx: &TestAppContext) -> Entity<OpenVault> {
        self.workspace(cx)
            .read_with(cx, |workspace, _| workspace.vault().clone())
    }

    pub fn update<R>(
        &self,
        cx: &mut TestAppContext,
        update: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> R {
        let workspace = self.workspace(cx);
        let result = cx
            .update_window(self.shell.into(), |_, window, cx| {
                workspace.update(cx, |workspace, cx| update(workspace, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        result
    }

    pub fn open_note(&self, path: &str, cx: &mut TestAppContext) {
        self.update(cx, |workspace, window, cx| {
            workspace.open_path(vault_path(path), None, window, cx);
        });
    }

    /// The text of the note in the active tab, saved or not.
    pub fn text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        document.read_with(cx, |document, cx| {
            document.buffer().read(cx).snapshot().to_string()
        })
    }

    pub fn document(&self, cx: &TestAppContext) -> Entity<Document> {
        self.workspace(cx).read_with(cx, |workspace, cx| {
            let note = workspace.pane().read(cx).active_note().unwrap();
            note.read(cx).document().clone()
        })
    }

    pub fn act(&self, action: impl Action, cx: &mut TestAppContext) {
        cx.dispatch_action(self.shell.into(), action);
        cx.run_until_parked();
    }

    /// Presses and releases each key. A focused button acts on the release.
    pub fn keys(&self, keys: &'static str, cx: &mut TestAppContext) {
        let os = cx.update(|cx| cx.platform_info().os);
        for key in keys.split_whitespace() {
            cx.simulate_keystrokes(self.shell.into(), key);
            let keystroke = Keystroke::parse_with_os(key, os).unwrap();
            let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
            visual.simulate_event(KeyUpEvent { keystroke });
            cx.run_until_parked();
        }
    }

    pub fn typed(&self, text: &str, cx: &mut TestAppContext) {
        cx.simulate_input(self.shell.into(), text);
        cx.run_until_parked();
    }

    /// Clicks the element that `debug_selector` names.
    pub fn click(&self, name: &'static str, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        let place = visual.debug_bounds(name).unwrap().center();
        visual.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    pub fn answer(&self, button: &str, cx: &mut TestAppContext) {
        let visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.simulate_prompt_answer(button);
        cx.run_until_parked();
    }

    /// Turns a screen reader on. [`said`](Self::said) has what it says from then on.
    pub fn listen(&self, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.simulate_accessibility_activation();
        visual.run_until_parked();
    }

    pub fn said(&self, cx: &mut TestAppContext) -> Vec<String> {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        visual.run_until_parked();
        let tree = visual.update(|window, _| window.debug_a11y_tree_json());
        let tree: Value = serde_json::from_str(&tree.unwrap()).unwrap();
        let nodes = tree["nodes"].as_object().unwrap().values();
        let words = nodes.filter(|node| node["aria"]["role"] == "Label");
        let words = words.filter_map(|node| node["aria"]["value"].as_str());
        let mut words: Vec<_> = words.map(str::to_owned).collect();
        words.sort();
        words
    }

    pub fn shows(&self, name: &'static str, cx: &mut TestAppContext) -> bool {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        visual.debug_bounds(name).is_some()
    }

    pub fn on_disk(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }

    /// Writes a file as another program does. The file system watcher has no part in it, because
    /// no test may depend on its timing.
    pub fn write_outside(&self, path: &str, text: &str, cx: &mut TestAppContext) {
        write(self.folder.path(), path, text);
        self.rescan(cx);
    }

    pub fn rescan(&self, cx: &mut TestAppContext) {
        let vault = self.vault(cx);
        let vault = vault.read_with(cx, |vault, _| vault.vault().clone());
        vault.rescan().unwrap();
        cx.run_until_parked();
    }

    /// Lets time pass until typed text is saved.
    pub fn save(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(workspace::SAVE_DELAY);
        cx.run_until_parked();
    }
}

pub fn write(root: &Path, path: &str, text: &str) {
    let location = root.join(path);
    fs::create_dir_all(location.parent().unwrap()).unwrap();
    fs::write(location, text).unwrap();
}
