use marketplace::{InstallError, Kind, PackageError, clean_up, uninstall};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::support::{FakeWeb, TestVault, plugin_manifest};

fn owned<const N: usize>(files: [(&str, &str); N]) -> Vec<(String, String)> {
    let files = files.map(|(path, content)| (path.to_owned(), content.to_owned()));
    files.to_vec()
}

#[test]
fn an_update_replaces_the_code_and_keeps_what_the_plugin_stored() {
    let mut web = FakeWeb::new();
    let first = plugin_manifest("1.0.0", "dist/old.js");
    let digest = "sha256:dffd6021bb2bd5b0af676290809ec3a53191dd81c7f70a4b28688a362182986f";
    let files = [
        ("manifest.json", &*first, None),
        ("old.js", "Hello, World!", Some(digest)),
        ("styles.css", "a {}", None),
    ];
    web.release("v1.0.0", &files);
    let test = TestVault::new(&[]);
    let package = web.package(Kind::Plugin).unwrap();
    let folder = package.id.folder(Kind::Plugin).unwrap();
    package.install(&test.vault, &folder).unwrap();
    let code = [
        ("calendar/dist/old.js", "Hello, World!"),
        ("calendar/manifest.json", &first),
        ("calendar/styles.css", "a {}"),
    ];
    assert_eq!(test.files(Kind::Plugin), owned(code));

    for (file, content) in [(".state", "s"), ("data/days.json", "[1]")] {
        let path = folder.resolve(file).unwrap();
        test.vault.create(&path, content).unwrap();
    }
    let second = plugin_manifest("1.1.0", "index.js");
    let files = [("manifest.json", &*second, None), ("index.js", "new", None)];
    web.release("v1.1.0", &files);
    let package = web.package(Kind::Plugin).unwrap();
    package.install(&test.vault, &folder).unwrap();
    let all = [
        ("calendar/.state", "s"),
        ("calendar/data/days.json", "[1]"),
        ("calendar/index.js", "new"),
        ("calendar/manifest.json", &second),
    ];
    assert_eq!(test.files(Kind::Plugin), owned(all));

    uninstall(&test.vault, &folder).unwrap();
    assert_eq!(test.files(Kind::Plugin), []);
}

#[test]
fn a_release_that_is_not_right_is_not_installed() {
    let mut web = FakeWeb::new();
    let good = plugin_manifest("1.0.0", "main.js");
    let wrong = format!("sha256:{}", "0".repeat(64));
    let files = [
        ("manifest.json", &*good, None),
        ("main.js", "x", Some(&*wrong)),
    ];
    web.release("v1.0.0", &files);
    let error = web.package(Kind::Plugin).unwrap_err();
    assert!(matches!(error, PackageError::Changed(_)), "{error}");

    web.release("v1.0.0", &[("manifest.json", &good, None)]);
    let error = web.package(Kind::Plugin).unwrap_err();
    assert!(matches!(error, PackageError::Missing(_)), "{error}");

    let outside = plugin_manifest("1.0.0", "../../../main.js");
    let files = [("manifest.json", &*outside, None), ("main.js", "x", None)];
    web.release("v1.0.0", &files);
    let error = web.package(Kind::Plugin).unwrap_err();
    assert!(matches!(error, PackageError::Path(_)), "{error}");

    let other = good.replace("\"calendar\"", "\"other\"");
    let files = [("manifest.json", &*other, None), ("main.js", "x", None)];
    web.release("v1.0.0", &files);
    let error = web.package(Kind::Plugin).unwrap_err();
    assert!(matches!(error, PackageError::OtherId(_)), "{error}");

    let files = [("manifest.json", &*good, None), ("main.js", "x", None)];
    web.release("v1.0.0", &files);
    let blocked =
        json!([{ "kind": "plugin", "id": "calendar", "reason": "", "versions": ["1.0.0"] }]);
    web.registry("main/blocked.json", &blocked);
    let error = web.package(Kind::Plugin).unwrap_err();
    assert!(matches!(error, PackageError::Refused(_)), "{error}");
}

#[test]
fn an_update_of_a_theme_brings_what_its_stylesheets_name_and_takes_the_old_ones() {
    const DARK: &str = "@font-face { font-family: New; src: url(../fonts/New.ttf) }
        @font-face { font-family: Lost; src: url(lost.otf) }
        body { --list-bullet-icon: url(../icons/dot.svg) }";
    let mut web = FakeWeb::new();
    let manifest = json!({
        "id": "calendar", "name": "calendar", "displayName": "Calendar", "author": "Ana",
        "version": "1.0.0", "colorschemes": { "dark": "css/dark.css", "light": "light.css" },
    });
    let manifest = manifest.to_string();
    let files = [
        ("manifest.json", &*manifest, None),
        ("dark.css", DARK, None),
        ("light.css", "light", None),
        ("New.ttf", "new font", None),
        ("dot.svg", "new icon", None),
    ];
    web.release("v1.0.0", &files);
    let old = "@font-face { font-family: Old; src: url(fonts/old.ttf) }";
    let test = TestVault::new(&[
        (".pitaya/themes/calendar/manifest.json", &manifest),
        (".pitaya/themes/calendar/css/dark.css", "dark"),
        (".pitaya/themes/calendar/light.css", old),
        (".pitaya/themes/calendar/fonts/old.ttf", "old font"),
        (".pitaya/themes/calendar/notes.txt", "mine"),
    ]);
    let package = web.package(Kind::Theme).unwrap();
    let folder = package.id.folder(Kind::Theme).unwrap();
    package.install(&test.vault, &folder).unwrap();
    let all = [
        ("calendar/css/dark.css", DARK),
        ("calendar/fonts/New.ttf", "new font"),
        ("calendar/icons/dot.svg", "new icon"),
        ("calendar/light.css", "light"),
        ("calendar/manifest.json", &manifest),
        ("calendar/notes.txt", "mine"),
    ];
    assert_eq!(test.files(Kind::Theme), owned(all));
}

#[test]
fn a_folder_that_holds_something_else_is_left_alone() {
    let mut web = FakeWeb::new();
    let manifest = plugin_manifest("1.0.0", "main.js");
    let files = [
        ("manifest.json", &*manifest, None),
        ("main.js", "new", None),
    ];
    web.release("v1.0.0", &files);
    let package = web.package(Kind::Plugin).unwrap();
    let folder = package.id.folder(Kind::Plugin).unwrap();
    let other = manifest.replace("\"calendar\"", "\"mine\"");
    for found in [None, Some("{ broken"), Some(&*other)] {
        let mut files = vec![(".pitaya/plugins/calendar/main.js", "mine")];
        files.extend(found.map(|found| (".pitaya/plugins/calendar/manifest.json", found)));
        let test = TestVault::new(&files);
        let before = test.files(Kind::Plugin);
        let error = package.install(&test.vault, &folder).unwrap_err();
        assert!(matches!(error, InstallError::Occupied(_)), "{error}");
        assert_eq!(test.files(Kind::Plugin), before);
    }
}

#[cfg(unix)]
#[test]
fn an_update_does_not_lose_what_it_cannot_keep() {
    let mut web = FakeWeb::new();
    let manifest = plugin_manifest("1.0.0", "main.js");
    let files = [
        ("manifest.json", &*manifest, None),
        ("main.js", "new", None),
    ];
    web.release("v1.0.0", &files);
    let test = TestVault::new(&[
        (".pitaya/plugins/calendar/manifest.json", &manifest),
        (".pitaya/plugins/calendar/main.js", "old"),
        ("Days.md", "days"),
    ]);
    let home = test.folder.path().join(".pitaya/plugins/calendar");
    std::os::unix::fs::symlink(test.folder.path().join("Days.md"), home.join("days")).unwrap();
    let before = test.files(Kind::Plugin);
    let package = web.package(Kind::Plugin).unwrap();
    let folder = package.id.folder(Kind::Plugin).unwrap();
    let error = package.install(&test.vault, &folder).unwrap_err();
    assert!(matches!(error, InstallError::CannotKeep(_)), "{error}");
    assert_eq!(test.files(Kind::Plugin), before);
    assert!(home.join("days").is_symlink());
}

#[test]
fn an_update_starts_from_the_version_that_a_failed_one_left_aside() {
    let mut web = FakeWeb::new();
    let manifest = plugin_manifest("1.0.0", "main.js");
    let files = [
        ("manifest.json", &*manifest, None),
        ("main.js", "new", None),
    ];
    web.release("v1.0.0", &files);
    let test = TestVault::new(&[
        (
            ".pitaya/plugins/.previous-calendar/manifest.json",
            &manifest,
        ),
        (".pitaya/plugins/.previous-calendar/main.js", "old"),
        (".pitaya/plugins/.previous-calendar/data.json", "[1]"),
    ]);
    let package = web.package(Kind::Plugin).unwrap();
    let folder = package.id.folder(Kind::Plugin).unwrap();
    package.install(&test.vault, &folder).unwrap();
    let all = [
        ("calendar/data.json", "[1]"),
        ("calendar/main.js", "new"),
        ("calendar/manifest.json", &manifest),
    ];
    assert_eq!(test.files(Kind::Plugin), owned(all));
}

#[test]
fn what_a_crash_left_is_put_right() {
    let test = TestVault::new(&[
        (".pitaya/plugins/.install-lost/main.js", "half"),
        (".pitaya/plugins/.previous-lost/main.js", "old"),
        (".pitaya/plugins/.previous-done/main.js", "old"),
        (".pitaya/plugins/done/main.js", "new"),
    ]);
    assert!(clean_up(&test.vault).unwrap());
    assert!(!clean_up(&test.vault).unwrap());
    let all = [("done/main.js", "new"), ("lost/main.js", "old")];
    assert_eq!(test.files(Kind::Plugin), owned(all));
}
