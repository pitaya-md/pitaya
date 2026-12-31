use std::{cell::Cell, fs, rc::Rc, time::Duration};

use gpui::{AppContext, Entity, TestAppContext};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use settings::{ColorScheme, FontSize};
use settings_ui::{LoadedConfig, VaultConfig};
use tempfile::TempDir;
use vault::{Vault, VaultPath};

struct TestConfig {
    folder: TempDir,
    config: Entity<VaultConfig>,
}

impl TestConfig {
    fn open(app_json: &str, cx: &mut TestAppContext) -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join(".pitaya")).unwrap();
        fs::write(folder.path().join(".pitaya/app.json"), app_json).unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        let loaded = LoadedConfig::read(&vault);
        let config = cx.new(|cx| VaultConfig::new(vault, loaded, cx));
        Self { folder, config }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.folder.path().join(".pitaya").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn stored(&self, name: &str) -> Value {
        let path = self.folder.path().join(".pitaya").join(name);
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    fn changed(&self, path: &str, cx: &mut TestAppContext) {
        let paths = [VaultPath::parse(path).unwrap()];
        self.config
            .update(cx, |config, cx| config.files_changed(&paths, cx));
        cx.run_until_parked();
    }

    fn scheme(&self, cx: &mut TestAppContext) -> ColorScheme {
        self.config.read_with(cx, |config, cx| {
            config.settings.read(cx).get().appearance.color_scheme
        })
    }

    fn choose(&self, scheme: ColorScheme, cx: &mut TestAppContext) {
        let settings = self
            .config
            .read_with(cx, |config, _| config.settings.clone());
        settings.update(cx, |settings, cx| {
            settings.update(
                move |settings| settings.appearance.color_scheme = scheme,
                cx,
            );
        });
    }

    fn failure(&self, cx: &mut TestAppContext) -> Option<String> {
        self.config.read_with(cx, |config, cx| {
            config.settings.read(cx).failure().map(ToString::to_string)
        })
    }
}

#[gpui::test]
fn a_change_shows_at_once_and_reaches_the_file(cx: &mut TestAppContext) {
    let test = TestConfig::open(r#"{"mine": 1}"#, cx);
    test.choose(ColorScheme::Dark, cx);
    assert_eq!(test.scheme(cx), ColorScheme::Dark);
    test.choose(ColorScheme::Light, cx);
    cx.run_until_parked();
    assert_eq!(test.scheme(cx), ColorScheme::Light);
    assert_eq!(
        test.stored("app.json"),
        json!({"mine": 1, "appearance": {"colorscheme": "light"}})
    );
}

#[gpui::test]
fn follows_other_programs_and_notifies_once(cx: &mut TestAppContext) {
    let test = TestConfig::open("{}", cx);
    let notified = Rc::new(Cell::new(0));
    let count = Rc::clone(&notified);
    let settings = test
        .config
        .read_with(cx, |config, _| config.settings.clone());
    let _subscription =
        cx.update(|cx| cx.observe(&settings, move |_, _| count.set(count.get() + 1)));

    test.write(
        "app.json",
        r#"{"appearance": {"colorscheme": "dark", "uiFontSize": 18}}"#,
    );
    test.changed(".pitaya/hotkeys.json", cx);
    assert_eq!(test.scheme(cx), ColorScheme::System);
    test.changed(".pitaya/app.json", cx);
    test.changed(".pitaya/app.json", cx);
    assert_eq!(test.scheme(cx), ColorScheme::Dark);
    assert_eq!(notified.get(), 1);
    let size = settings.read_with(cx, |settings, _| settings.get().appearance.ui_font_size);
    assert_eq!(size, FontSize::clamped(18.));
}

#[gpui::test]
fn a_change_wins_over_a_file_that_is_still_being_read(cx: &mut TestAppContext) {
    let test = TestConfig::open("{}", cx);
    test.write(
        "app.json",
        r#"{"appearance": {"colorscheme": "dark", "uiFontSize": 18}}"#,
    );
    let paths = [VaultPath::parse(".pitaya/app.json").unwrap()];
    test.config
        .update(cx, |config, cx| config.files_changed(&paths, cx));
    test.choose(ColorScheme::Light, cx);
    cx.run_until_parked();
    assert_eq!(test.scheme(cx), ColorScheme::Light);
    assert_eq!(
        test.stored("app.json"),
        json!({"appearance": {"colorscheme": "light", "uiFontSize": 18}})
    );
}

#[gpui::test]
fn a_broken_file_keeps_the_last_settings_and_says_so(cx: &mut TestAppContext) {
    let test = TestConfig::open(r#"{"appearance": {"colorscheme": "dark"}}"#, cx);
    test.write("app.json", "{");
    test.changed(".pitaya/app.json", cx);
    assert_eq!(test.scheme(cx), ColorScheme::Dark);
    assert!(test.failure(cx).is_some());

    test.choose(ColorScheme::Light, cx);
    cx.run_until_parked();
    assert_eq!(test.scheme(cx), ColorScheme::Dark, "it could not be saved");

    test.write("app.json", r#"{"appearance": {"colorscheme": "light"}}"#);
    test.changed(".pitaya", cx);
    assert_eq!(test.scheme(cx), ColorScheme::Light);
    assert_eq!(test.failure(cx), None);
}

#[gpui::test]
fn many_changes_become_few_writes(cx: &mut TestAppContext) {
    let test = TestConfig::open("{}", cx);
    let size = |size: f64, cx: &mut TestAppContext| {
        test.config.update(cx, |config, cx| {
            config.settings.update(cx, |settings, cx| {
                let size = FontSize::clamped(size);
                settings.update(move |all| all.appearance.ui_font_size = size, cx);
            });
        });
        cx.run_until_parked();
    };
    let stored = || test.stored("app.json")["appearance"]["uiFontSize"].clone();
    size(12., cx);
    assert_eq!(stored(), json!(12));
    for step in 13..=18 {
        size(f64::from(step), cx);
        assert_eq!(stored(), json!(12));
    }
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    assert_eq!(stored(), json!(18));
}

/// Sync or another program can write the file while a change waits.
#[gpui::test]
fn a_change_that_waits_keeps_what_another_program_wrote(cx: &mut TestAppContext) {
    let test = TestConfig::open("{}", cx);
    let choose = |theme: &'static str, cx: &mut TestAppContext| {
        test.config.update(cx, |config, cx| {
            config.settings.update(cx, |settings, cx| {
                let change = move |all: &mut settings::VaultSettings| {
                    let themes = &mut all.appearance.theme_options;
                    themes.insert(theme.into(), json!({ "size": 1 }));
                };
                settings.update(change, cx);
            });
        });
        cx.run_until_parked();
    };
    choose("one", cx);
    choose("two", cx);
    let text = r#"{"theirs": 1, "editor": {"tabSize": 8}, "appearance": {
        "uiFontSize": 17, "themeOptions": {"one": {"size": 1}, "three": {"size": 3}}}}"#;
    test.write("app.json", text);
    test.changed(".pitaya/app.json", cx);
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();

    let stored = test.stored("app.json");
    assert_eq!(stored["theirs"], json!(1));
    assert_eq!(stored["editor"]["tabSize"], json!(8));
    assert_eq!(stored["appearance"]["uiFontSize"], json!(17));
    let options = json!({ "one": { "size": 1 }, "two": { "size": 1 }, "three": { "size": 3 } });
    assert_eq!(stored["appearance"]["themeOptions"], options);
    test.config.read_with(cx, |config, cx| {
        let settings = config.settings.read(cx).get();
        assert_eq!(settings.appearance.ui_font_size.get(), 17.);
        assert_eq!(settings.appearance.theme_options.len(), 3);
    });
}

#[gpui::test]
fn a_change_is_saved_after_the_vault_closed(cx: &mut TestAppContext) {
    let test = TestConfig::open("{}", cx);
    test.choose(ColorScheme::Light, cx);
    cx.run_until_parked();
    test.choose(ColorScheme::Dark, cx);
    let TestConfig { folder, config } = test;
    cx.update(|_| drop(config));
    cx.run_until_parked();
    let stored = fs::read_to_string(folder.path().join(".pitaya/app.json")).unwrap();
    assert!(stored.contains("dark"), "{stored}");
}
