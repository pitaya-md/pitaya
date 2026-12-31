#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{
    AppContext, Context, Global, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext,
    Window, WindowHandle, div,
};
use onboarding::{AccountScreens, Accounts};
use pretty_assertions::assert_eq;
use settings::{ColorScheme, Exclusions, VaultSettings};
use settings_ui::DeviceConfig;
use tempfile::TempDir;
use ui::ThemeContext;
use workspace::{AppStore, Command, Commands, Shell};

const WELCOME: &str = "Welcome to Pitaya.md";

/// The commands that the page led to.
#[derive(Default)]
struct Asked(Vec<&'static str>);

impl Global for Asked {}

/// What another crate shows about an account.
struct NoAccount;

impl Render for NoAccount {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl AccountScreens for NoAccount {
    fn can_go_back(&self) -> bool {
        true
    }

    fn go_back(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    fn come_back(&mut self, _: &mut Context<Self>) {}

    fn connect(&mut self, _: PathBuf, _: &mut Window, _: &mut Context<Self>) {}
}

/// A window of an app that knows no vault yet.
struct Start {
    shell: WindowHandle<Shell>,
    folder: TempDir,
    _data: TempDir,
}

impl Start {
    fn new(cx: &mut TestAppContext) -> Self {
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            ui::init(cx);
            DeviceConfig::init(data.path(), cx);
            workspace::init(AppStore::load(data.path().join("state.json")), cx);
            onboarding::init(cx).unwrap();
            let commands = ["sync.settings", "import.obsidian-settings"].map(|id| {
                Command::in_workspace(id, id, move |_, _, cx| {
                    cx.default_global::<Asked>().0.push(id);
                })
            });
            Commands::register("Test", commands, cx).unwrap();
            Accounts::set(|_, _, _, cx| cx.new(|_| NoAccount).into(), cx);
        });
        let shell = cx.add_window(Shell::new);
        cx.run_until_parked();
        Self {
            shell,
            folder: tempfile::tempdir().unwrap(),
            _data: data,
        }
    }

    fn click(&self, name: &'static str, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        let place = visual.debug_bounds(name).unwrap().center();
        visual.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    fn shows(&self, name: &'static str, cx: &mut TestAppContext) -> bool {
        let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
        visual.update(|window, _| window.refresh());
        visual.debug_bounds(name).is_some()
    }

    fn choose(&self, button: &'static str, folder: &Path, cx: &mut TestAppContext) {
        self.click(button, cx);
        let folder = folder.to_owned();
        cx.simulate_path_prompt_response(|_| Some(vec![folder]));
        cx.run_until_parked();
    }

    fn settings(&self, cx: &mut TestAppContext) -> VaultSettings {
        let shell = self
            .shell
            .read_with(cx, |shell, _| shell.workspace().cloned());
        shell.unwrap().unwrap().read_with(cx, |workspace, cx| {
            let config = workspace.vault().read(cx).config().read(cx);
            config.settings.read(cx).get().clone()
        })
    }

    /// The folder of the vault in the window, and the note that shows.
    fn vault(&self, cx: &mut TestAppContext) -> Option<(String, Option<String>)> {
        for _ in 0..3 {
            let mut visual = VisualTestContext::from_window(self.shell.into(), cx);
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.refresh();
            });
            cx.run_until_parked();
        }
        let shell = self
            .shell
            .read_with(cx, |shell, _| shell.workspace().cloned());
        shell.unwrap()?.read_with(cx, |workspace, cx| {
            let location = workspace.vault().read(cx).vault().location().to_owned();
            let note = workspace.pane().read(cx).active_note();
            let note = note.map(|note| note.read(cx).document().read(cx).path().to_string());
            let name = location.file_name().unwrap().to_string_lossy().into_owned();
            Some((name, note))
        })
    }
}

#[gpui::test]
fn a_first_vault_is_made_and_starts_with_a_note(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    start.click("start.local", cx);
    start.click("start.create", cx);
    start.choose("start.change", start.folder.path(), cx);
    cx.simulate_input(start.shell.into(), "Ideas");
    start.click("start.go", cx);

    start.click("start.back", cx);
    assert!(start.shows("start.name", cx));
    start.click("start.go", cx);
    start.click("start.dark", cx);
    cx.simulate_keystrokes(start.shell.into(), "enter");

    let vault = start.vault(cx).unwrap();
    assert_eq!(vault, ("Ideas".to_owned(), Some(WELCOME.to_owned())));
    assert!(start.folder.path().join("Ideas").join(WELCOME).is_file());
    assert_eq!(
        start.settings(cx).appearance.color_scheme,
        ColorScheme::Dark
    );
}

#[gpui::test]
fn a_new_vault_never_takes_a_folder_with_files(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let taken = start.folder.path().join("My Notes");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("mine.txt"), "mine").unwrap();
    start.click("start.local", cx);
    start.click("start.create", cx);
    start.choose("start.change", start.folder.path(), cx);
    start.click("start.go", cx);

    assert!(start.shows("start.problem", cx));
    assert_eq!(start.vault(cx), None);
    assert_eq!(fs::read_dir(&taken).unwrap().count(), 1);
}

#[gpui::test]
fn a_folder_with_notes_opens_as_it_is(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let notes = start.folder.path().join("Notes");
    fs::create_dir_all(notes.join("sub")).unwrap();
    fs::write(notes.join("sub/a.md"), "mine").unwrap();
    fs::create_dir_all(notes.join("old [1], b/sub")).unwrap();
    fs::write(notes.join("old [1], b/b.md"), "old").unwrap();
    start.click("start.local", cx);
    start.choose("start.open", &notes, cx);
    start.click("start.all", cx);
    start.click("start.item.sub", cx);
    start.click("start.go", cx);
    start.click("start.back", cx);
    start.click("start.go", cx);
    start.click("start.go", cx);

    assert_eq!(start.vault(cx), Some(("Notes".to_owned(), None)));
    let excluded = Exclusions::from_valid(&start.settings(cx).files.exclude_patterns);
    let shell = start
        .shell
        .read_with(cx, |shell, _| shell.workspace().cloned());
    let shown = shell.unwrap().unwrap().read_with(cx, |workspace, cx| {
        let files = workspace.vault().read(cx).vault().snapshot();
        let shown = excluded
            .visible(&files)
            .map(|entry| entry.path().to_string());
        shown.collect::<Vec<_>>()
    });
    assert_eq!(shown, ["sub", "sub/a.md"]);
    assert_eq!(fs::read_to_string(notes.join("sub/a.md")).unwrap(), "mine");
    assert!(!notes.join(WELCOME).exists());
}

#[gpui::test]
fn an_obsidian_vault_leads_to_its_settings(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let notes = start.folder.path().join("Notes");
    fs::create_dir_all(notes.join(".obsidian")).unwrap();
    fs::write(notes.join("a.md"), "mine").unwrap();
    start.click("start.local", cx);
    start.choose("start.open", &notes, cx);
    start.click("start.go", cx);

    assert_eq!(start.vault(cx), Some(("Notes".to_owned(), None)));
    let asked = cx.update(|cx| std::mem::take(cx.default_global::<Asked>()).0);
    assert_eq!(asked, ["import.obsidian-settings"]);
}

#[gpui::test]
fn a_vault_that_did_not_open_leaves_nothing_to_the_next_one(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let lost = start.folder.path().join("Lost");
    let notes = start.folder.path().join("Notes");
    fs::create_dir(&lost).unwrap();
    fs::create_dir_all(notes.join(".pitaya")).unwrap();
    start.click("start.local", cx);
    start.choose("start.open", &lost, cx);
    start.click("start.go", cx);
    fs::remove_dir(&lost).unwrap();
    start.click("start.go", cx);
    assert!(start.shows("start.problem", cx));

    let shell = start.shell;
    cx.update(|cx| workspace::open_vault(notes.clone(), Some(shell), cx));
    cx.run_until_parked();
    assert_eq!(start.vault(cx), Some(("Notes".to_owned(), None)));
    assert!(!notes.join(WELCOME).exists());
}

#[gpui::test]
fn a_window_without_a_vault_leaves_the_look_of_the_active_one(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    start.click("start.local", cx);
    start.click("start.create", cx);
    start.choose("start.change", start.folder.path(), cx);
    start.click("start.go", cx);
    start.click("start.dark", cx);
    start.click("start.go", cx);
    start.vault(cx).unwrap();
    let is_dark = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().is_dark());
    assert!(is_dark(cx));

    let other = cx.add_window(Shell::new);
    cx.run_until_parked();
    let activate = |_: &mut Shell, window: &mut Window, _: &mut Context<Shell>| {
        window.activate_window();
    };
    start.shell.update(cx, activate).unwrap();
    cx.run_until_parked();
    assert!(is_dark(cx));

    let lost = start.folder.path().join("Lost");
    cx.update(|cx| workspace::open_vault(lost, Some(other), cx));
    cx.run_until_parked();
    assert!(is_dark(cx));
}

#[cfg(unix)]
#[gpui::test]
fn a_link_to_a_vault_is_no_second_vault(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let notes = start.folder.path().join("Notes");
    let link = start.folder.path().join("Link");
    fs::create_dir(&notes).unwrap();
    std::os::unix::fs::symlink(&notes, &link).unwrap();
    let shell = start.shell;
    cx.update(|cx| workspace::open_vault(link, Some(shell), cx));
    cx.run_until_parked();

    let known = cx.update(|cx| AppStore::state(cx).vaults.clone());
    let known: Vec<_> = known.into_iter().map(|vault| vault.path).collect();
    assert_eq!(known, [notes.canonicalize().unwrap()]);
}
