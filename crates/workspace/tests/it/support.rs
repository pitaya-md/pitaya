use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{
    Action, AppContext, Context, Entity, KeyUpEvent, Keystroke, Modifiers, OperatingSystem,
    PlatformInfo, TestAppContext, VisualTestContext, Window, WindowHandle,
};
use serde_json::Value;
use settings_ui::SettingsWindow;
use tempfile::TempDir;
use vault::VaultPath;
use workspace::{
    AppStore, Document, LoadedVault, OpenVault, OpenedDocument, Shell, Workspace,
    actions::CloseWindow,
};

/// A vault in a folder of its own. `rescan` takes the place of the file system watcher, whose
/// timing no test may depend on.
pub struct TestVault {
    pub folder: Folder,
    pub vault: Entity<OpenVault>,
}

pub enum Folder {
    Temporary(TempDir),
    Given(PathBuf),
}

impl Folder {
    pub fn path(&self) -> &Path {
        match self {
            Self::Temporary(folder) => folder.path(),
            Self::Given(folder) => folder,
        }
    }
}

impl TestVault {
    pub fn new(files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, content) in files {
            write(folder.path(), path, content);
        }
        Self::open_folder(Folder::Temporary(folder), cx)
    }

    pub fn at(folder: PathBuf, cx: &mut TestAppContext) -> Self {
        Self::open_folder(Folder::Given(folder), cx)
    }

    fn open_folder(folder: Folder, cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let loaded = LoadedVault::open(folder.path()).unwrap();
        let vault = cx.new(|cx| OpenVault::new(loaded, cx));
        cx.run_until_parked();
        Self { folder, vault }
    }

    pub fn write(&self, path: &str, content: &str) {
        write(self.folder.path(), path, content);
    }

    pub fn on_disk(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }

    pub fn notes(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![self.folder.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let location = entry.unwrap().path();
                let relative = location.strip_prefix(self.folder.path()).unwrap();
                if relative.starts_with(".pitaya") {
                    continue;
                }
                if location.is_dir() {
                    folders.push(location);
                } else {
                    found.push(relative.to_str().unwrap().to_owned());
                }
            }
        }
        found.sort_unstable();
        found
    }

    pub fn rescan(&self, cx: &mut TestAppContext) {
        let vault = self.vault.read_with(cx, |vault, _| vault.vault().clone());
        vault.rescan().unwrap();
        cx.run_until_parked();
    }

    pub fn open(&self, path: &str, cx: &mut TestAppContext) -> Entity<Document> {
        self.try_open(path, cx).unwrap()
    }

    pub fn try_open(&self, path: &str, cx: &mut TestAppContext) -> OpenedDocument {
        let opened = self
            .vault
            .update(cx, |vault, cx| vault.open_document(&vault_path(path), cx));
        cx.run_until_parked();
        cx.foreground_executor().block_test(opened)
    }

    /// Every text in `.pitaya/recovered`.
    pub fn recovered(&self, cx: &TestAppContext) -> Vec<String> {
        let vault = self.vault.read_with(cx, |vault, _| vault.vault().clone());
        let items = vault.recovered().unwrap();
        let texts = items
            .iter()
            .map(|item| String::from_utf8(vault.read_recovered(&item.id).unwrap()).unwrap());
        texts.collect()
    }
}

fn write(root: &Path, path: &str, content: &str) {
    let location = root.join(path);
    fs::create_dir_all(location.parent().unwrap()).unwrap();
    fs::write(location, content).unwrap();
}

pub fn vault_path(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

pub fn text(document: &Entity<Document>, cx: &TestAppContext) -> String {
    document.read_with(cx, |document, cx| {
        document.buffer().read(cx).snapshot().to_string()
    })
}

pub fn replace_text(document: &Entity<Document>, text: &str, cx: &mut TestAppContext) {
    let buffer = document.read_with(cx, |document, _| document.buffer().clone());
    buffer.update(cx, |buffer, cx| {
        let whole = 0..buffer.snapshot().len();
        buffer.edit([(whole, text)], cx).unwrap();
    });
}

/// A window on a vault in a folder of its own, with the app around it.
pub struct TestWindow {
    pub folder: TempDir,
    pub data: TempDir,
    pub shell: WindowHandle<Shell>,
}

impl TestWindow {
    pub fn new(files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, content) in files {
            write(folder.path(), path, content);
        }
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            env_logger::builder().is_test(true).try_init().ok();
            ui::init(cx);
            settings_ui::init(cx);
            workspace::init(AppStore::load(data.path().join("state.json")), cx);
        });
        let shell = Self::open(folder.path(), cx);
        Self {
            folder,
            data,
            shell,
        }
    }

    pub fn open(root: &Path, cx: &mut TestAppContext) -> WindowHandle<Shell> {
        let root = root.canonicalize().unwrap();
        let shell = cx.add_window(|window, cx| {
            let mut shell = Shell::new(window, cx);
            shell.open(root, window, cx);
            shell
        });
        cx.update_window(shell.into(), |_, window, _| window.activate_window())
            .unwrap();
        settle(cx);
        shell
    }

    /// Opens the vault again in a new window, after this one closed.
    pub fn reopen(&mut self, cx: &mut TestAppContext) {
        self.shell = Self::open(self.folder.path(), cx);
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
        settle(cx);
        result
    }

    pub fn open_note(&self, path: &str, cx: &mut TestAppContext) {
        self.update(cx, |workspace, window, cx| {
            workspace.open_path(vault_path(path), None, window, cx);
        });
    }

    pub fn act(&self, action: impl Action, cx: &mut TestAppContext) {
        cx.dispatch_action(self.shell.into(), action);
        settle(cx);
    }

    /// Types right after an action, before the app does any work in between.
    pub fn act_and_type(&self, action: impl Action, keys: &'static str, cx: &mut TestAppContext) {
        cx.update_window(self.shell.into(), |_, window, cx| {
            window.dispatch_action(Box::new(action), cx);
        })
        .unwrap();
        for key in keys.split_whitespace() {
            let key = Keystroke::parse(key).unwrap();
            cx.update_window(self.shell.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_keystroke(key, cx);
            })
            .unwrap();
        }
        settle(cx);
    }

    pub fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.shell.into(), keys);
        settle(cx);
    }

    pub fn typed(&self, text: &str, cx: &mut TestAppContext) {
        cx.simulate_input(self.shell.into(), text);
        settle(cx);
    }

    /// Clicks the element that `debug_selector` names.
    pub fn click(&self, name: &'static str, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        let place = visual.debug_bounds(name).unwrap().center();
        visual.simulate_click(place, Modifiers::none());
        settle(cx);
    }

    pub fn shows(&self, name: &'static str, cx: &mut TestAppContext) -> bool {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        visual.debug_bounds(name).is_some()
    }

    /// The tabs of every pane, with a star at the active ones.
    pub fn tabs(&self, cx: &TestAppContext) -> Vec<Vec<String>> {
        self.workspace(cx).read_with(cx, |workspace, cx| {
            let panes = workspace.panes().map(|pane| {
                let pane = pane.read(cx);
                let active = pane.active_path();
                let tabs = pane.paths().map(|path| {
                    let star = if Some(path) == active { "*" } else { "" };
                    format!("{path}{star}")
                });
                tabs.collect()
            });
            panes.collect()
        })
    }

    pub fn document(&self, cx: &TestAppContext) -> Entity<Document> {
        self.workspace(cx).read_with(cx, |workspace, cx| {
            let view = workspace.pane().read(cx).active_note().unwrap();
            view.read(cx).document().clone()
        })
    }

    pub fn on_disk(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }

    /// Has another program write a file, and tells the vault instead of the file system watcher.
    pub fn write_outside(&self, path: &str, content: &str, cx: &mut TestAppContext) {
        write(self.folder.path(), path, content);
        let vault = self.workspace(cx).read_with(cx, |workspace, cx| {
            workspace.vault().read(cx).vault().clone()
        });
        vault.rescan().unwrap();
        settle(cx);
    }

    /// Opens the settings as the user does.
    pub fn settings(&self, page: &str, cx: &mut TestAppContext) -> &'static mut VisualTestContext {
        self.keys("secondary-,", cx);
        let settings = settings_windows(cx)[0];
        let settings = VisualTestContext::from_window(settings.into(), cx).into_mut();
        settings.update(|window, _| window.activate_window());
        settings.simulate_accessibility_activation();
        settings.run_until_parked();
        tab_to(settings, page);
        press(settings, "space");
        settings
    }

    pub fn is_open(&self, cx: &TestAppContext) -> bool {
        cx.windows().contains(&self.shell.into())
    }

    /// Asks for the window to close, as its red button does on a Mac. The app stays there.
    pub fn close(&self, cx: &mut TestAppContext) {
        let here = cx.update(|cx| cx.platform_info());
        let os = OperatingSystem::Mac;
        cx.set_platform_info(PlatformInfo { os, ..here });
        self.act(CloseWindow, cx);
        cx.set_platform_info(here);
    }
}

pub fn settings_windows(cx: &TestAppContext) -> Vec<WindowHandle<SettingsWindow>> {
    let windows = cx.windows().into_iter();
    windows.filter_map(|window| window.downcast()).collect()
}

/// Presses and releases each of the keys, because buttons act on the release.
pub fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        let os = cx.update(|_, cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(key, os).unwrap();
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    cx.run_until_parked();
}

fn accessibility_tree(cx: &mut VisualTestContext) -> Value {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    serde_json::from_str(&tree.unwrap()).unwrap()
}

/// The labels of everything in the window that assistive technology sees.
pub fn labels(cx: &mut VisualTestContext) -> Vec<String> {
    let tree = accessibility_tree(cx);
    let nodes = tree["nodes"].as_object().unwrap().values();
    let labels = nodes.filter_map(|node| node["aria"]["label"].as_str());
    labels.map(str::to_owned).collect()
}

/// Presses `tab` until the focus is on the control with this label.
pub fn tab_to(cx: &mut VisualTestContext, label: &str) {
    let mut seen = Vec::new();
    for _ in 0..80 {
        let tree = accessibility_tree(cx);
        let focused = tree["gpui_focus"].as_str().map(|id| &tree["nodes"][id]);
        let focused = focused.and_then(|node| node["aria"]["label"].as_str());
        if focused == Some(label) {
            return;
        }
        seen.push(focused.map(str::to_owned));
        press(cx, "tab");
    }
    panic!("the keyboard does not reach {label}, only {seen:?}");
}

/// Replaces the text of a field in the settings.
pub fn write_in(cx: &mut VisualTestContext, label: &str, text: &str) {
    tab_to(cx, label);
    press(cx, "secondary-a");
    cx.simulate_input(text);
    press(cx, "enter");
}

fn settle(cx: &mut TestAppContext) {
    cx.run_until_parked();
}
