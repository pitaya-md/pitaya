use std::{fs, path::Path};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use settings::{ColorScheme, DeviceFile, Error, FontSize, TabSize, VaultFile, VaultSettings};
use tempfile::TempDir;
use vault::Vault;

struct TestVault {
    folder: TempDir,
    vault: Vault,
}

impl TestVault {
    fn new(app_json: Option<&str>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join(".pitaya")).unwrap();
        if let Some(app_json) = app_json {
            fs::write(folder.path().join(".pitaya/app.json"), app_json).unwrap();
        }
        let (vault, _) = Vault::open(folder.path()).unwrap();
        Self { folder, vault }
    }

    fn app_json(&self) -> String {
        fs::read_to_string(self.folder.path().join(".pitaya/app.json")).unwrap()
    }
}

fn json_at(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_vault_without_settings_has_the_defaults_and_gets_no_file() {
    let test = TestVault::new(None);
    let settings = VaultSettings::load(&test.vault).unwrap();
    assert_eq!(settings, VaultSettings::default());
    VaultSettings::update(&test.vault, |settings| settings.editor.word_wrap = false).unwrap();
    let stored: Value = serde_json::from_str(&test.app_json()).unwrap();
    assert_eq!(stored, json!({"editor": {"wordWrap": false}}));
}

#[test]
fn a_change_keeps_what_the_app_does_not_understand() {
    let test = TestVault::new(Some(
        r#"{"future": [1], "editor": {"tabSize": 99, "folding": "no", "x": {}}, "tasks": 3}"#,
    ));
    let changed = VaultSettings::update(&test.vault, |settings| {
        settings.editor.use_spaces = false;
        settings.appearance.color_scheme = ColorScheme::Dark;
    });
    let changed = changed.unwrap();
    assert_eq!(changed.editor.tab_size, TabSize::clamped(2.));
    assert!(changed.editor.folding);
    let stored: Value = serde_json::from_str(&test.app_json()).unwrap();
    assert_eq!(
        stored,
        json!({
            "future": [1],
            "editor": {"tabSize": 99, "folding": "no", "x": {}, "useSpaces": false},
            "tasks": 3,
            "appearance": {"colorscheme": "dark"},
        })
    );
}

#[test]
fn a_setting_takes_the_place_of_an_invalid_value() {
    let test = TestVault::new(Some(r#"{"appearance": [], "editor": {"tabSize": "4"}}"#));
    VaultSettings::update(&test.vault, |settings| {
        settings.appearance.ui_font_size = FontSize::clamped(100.);
        settings.editor.tab_size = TabSize::clamped(4.);
    })
    .unwrap();
    let stored: Value = serde_json::from_str(&test.app_json()).unwrap();
    assert_eq!(
        stored,
        json!({"appearance": {"uiFontSize": 24}, "editor": {"tabSize": 4}})
    );
}

#[test]
fn a_file_that_is_not_json_is_an_error_and_stays() {
    for damaged in ["{\"editor\": {", "[]", ""] {
        let test = TestVault::new(Some(damaged));
        assert!(matches!(
            VaultSettings::load(&test.vault),
            Err(Error::Vault(vault::Error::InvalidState { .. }))
        ));
        VaultSettings::update(&test.vault, |settings| settings.editor.vim_mode = true).unwrap_err();
        assert_eq!(test.app_json(), damaged);
    }
}

#[test]
fn the_device_keeps_its_own_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data/settings.json");
    let file = DeviceFile::in_folder(path.parent().unwrap());
    assert!(file.load().unwrap().appearance.native_window_effects);

    file.update(|settings| settings.plugins.allow_community = true)
        .unwrap();
    assert_eq!(json_at(&path), json!({"plugins": {"allowCommunity": true}}));

    fs::write(&path, r#"{"future": 1, "updates": {"channel": "nightly"}}"#).unwrap();
    let changed = file.update(|settings| settings.updates.auto_check = false);
    assert!(!changed.unwrap().updates.auto_check);
    assert_eq!(
        json_at(&path),
        json!({"future": 1, "updates": {"channel": "nightly", "autoCheck": false}})
    );

    fs::write(&path, "nothing").unwrap();
    assert!(matches!(file.load(), Err(Error::InvalidFile { .. })));
    file.update(|settings| settings.updates.auto_check = true)
        .unwrap_err();
    assert_eq!(fs::read_to_string(&path).unwrap(), "nothing");
}

#[test]
fn two_changes_of_the_device_at_once_both_arrive() {
    let folder = tempfile::tempdir().unwrap();
    let file = DeviceFile::in_folder(folder.path());
    std::thread::scope(|scope| {
        scope.spawn(|| file.update(|settings| settings.updates.auto_check = false));
        scope.spawn(|| file.update(|settings| settings.plugins.allow_community = true));
    });
    let settings = file.load().unwrap();
    assert!(!settings.updates.auto_check && settings.plugins.allow_community);
}

#[test]
fn changes_in_the_shape_of_the_file_are_all_valid_or_none_arrives() {
    let test = TestVault::new(Some(r#"{"editor": {"x": 1}}"#));
    let changes = |changes: Value| VaultSettings::read_changes(changes.as_object().unwrap());
    let valid = json!({"editor": {"tabSize": 4}, "tasks": {"digestTime": "07:15"}});
    let changed = VaultSettings::update(&test.vault, changes(valid).unwrap()).unwrap();
    assert_eq!(changed.to_stored()["tasks"]["digestTime"], json!("07:15"));
    assert_eq!(changed.to_stored()["editor"]["wordWrap"], json!(true));
    let stored: Value = serde_json::from_str(&test.app_json()).unwrap();
    let expected = json!({"editor": {"x": 1, "tabSize": 4}, "tasks": {"digestTime": "07:15"}});
    assert_eq!(stored, expected);
    for invalid in [
        json!({"editor": {"tabSize": 99}}),
        json!({"editor": {"gone": 1}}),
    ] {
        assert!(matches!(changes(invalid), Err(Error::InvalidSetting(_))));
    }
}
