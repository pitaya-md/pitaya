#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    env::consts,
    fs::{self, Permissions},
    io::Cursor,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64ct::{Base64, Encoding};
use gpui::{App, TestAppContext};
use pretty_assertions::assert_eq;
use rustls::{
    SignatureScheme, crypto::aws_lc_rs::sign::any_eddsa_type, pki_types::PrivatePkcs8KeyDer,
    sign::SigningKey,
};
use serde_json::json;
use settings::UpdateChannel;
use settings_ui::DeviceConfig;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use test_window::TestWindow;
use updates::{Answer, Installation, Obstacle, Source, Start, Updates, Web, WebError};
use updates_ui::{State, Updater};
use url::Url;

const RELEASES: &str = "https://github.com/ana/pitaya/releases";
const PACKAGE: &[u8] = b"the new version of the app";

fn key() -> Arc<dyn SigningKey> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend([1; 32]);
    any_eddsa_type(&PrivatePkcs8KeyDer::from(der)).unwrap()
}

/// A server with the version 1.3.0.
struct Release;

impl Web for Release {
    fn get(&self, address: &Url, _: u64) -> Result<Answer, WebError> {
        let digest = Sha256::digest(PACKAGE);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let processor = match consts::ARCH {
            "aarch64" => "arm64",
            _ => "x64",
        };
        let package = json!({
            "type": "appimage",
            "url": format!("{RELEASES}/download/v1.3.0/Pitaya.AppImage"),
            "sha256": digest,
            "size": PACKAGE.len(),
        });
        let manifest = json!({
            "version": "1.3.0",
            "channel": "stable",
            "releasedAt": "2026-12-26T10:00:00Z",
            "notes": "Better",
            "platforms": { format!("linux-{processor}"): package },
        });
        let manifest = manifest.to_string().into_bytes();
        let name = address.path_segments().unwrap().next_back().unwrap();
        let content = match name {
            "pitaya-update.json" => manifest,
            "pitaya-update.json.sig" => {
                let key = key();
                let signer = key.choose_scheme(&[SignatureScheme::ED25519]).unwrap();
                Base64::encode_string(&signer.sign(&manifest).unwrap()).into()
            }
            _ => PACKAGE.to_vec(),
        };
        Ok(Answer {
            is_rest: false,
            body: Box::new(Cursor::new(content)),
        })
    }
}

/// The version 1.2.0 of an app that is an AppImage.
struct Installed {
    folder: TempDir,
}

impl Installed {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("Pitaya.AppImage"), "old").unwrap();
        Self { folder }
    }

    fn app(&self) -> PathBuf {
        self.folder.path().join("Pitaya.AppImage")
    }

    fn content(&self) -> Vec<u8> {
        fs::read(self.app()).unwrap()
    }

    fn window(
        &self,
        installation: Result<Installation, Obstacle>,
        cx: &mut TestAppContext,
    ) -> TestWindow {
        let folder = self.folder.path().to_owned();
        TestWindow::new(&[("Note.md", "")], |cx| init(&folder, installation, cx), cx)
    }
}

fn updates(folder: &Path, installation: Result<Installation, Obstacle>) -> Updates {
    version("1.2.0", folder, installation)
}

fn version(current: &str, folder: &Path, installation: Result<Installation, Obstacle>) -> Updates {
    let public = Base64::encode_string(key().public_key().unwrap().as_ref());
    let source = Source::new("ana/pitaya", &public).unwrap();
    let current = current.parse().unwrap();
    Updates::new(source, Arc::new(Release), installation, folder, current)
}

fn init(folder: &Path, installation: Result<Installation, Obstacle>, cx: &mut App) {
    DeviceConfig::init(folder, cx);
    updates_ui::follow(updates(folder, installation), cx).unwrap();
}

fn pass(time: Duration, cx: &mut TestAppContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

#[gpui::test]
fn a_new_version_comes_by_itself_and_is_installed_at_the_end(cx: &mut TestAppContext) {
    let installed = Installed::new();
    let window = installed.window(Ok(Installation::AppImage(installed.app())), cx);
    assert!(!window.shows("update-status", cx));
    pass(Duration::from_secs(11), cx);
    cx.update(|cx| {
        let updater = Updater::of(cx);
        assert!(matches!(updater.read(cx).state(), State::Ready(..)));
    });
    assert!(window.shows("update-status", cx));
    assert!(window.shows("toast.action", cx));
    assert_eq!(installed.content(), b"old");
    let next = updates(installed.folder.path(), Err(Obstacle::Foreign));
    assert!(!next.take_announcement(&"1.3.0".parse().unwrap()).unwrap());
    assert!(next.take_announcement(&"1.4.0".parse().unwrap()).unwrap());

    window.open_note("Note.md", cx);
    window.typed("last words", cx);
    cx.update(|cx| cx.shutdown());
    assert_eq!(window.on_disk("Note.md").unwrap(), "last words");
    assert_eq!(installed.content(), PACKAGE);
}

#[gpui::test]
fn a_refused_restart_and_a_choice_to_wait_leave_the_app_alone(cx: &mut TestAppContext) {
    let installed = Installed::new();
    let settings = r#"{ "updates": { "installOnQuit": false } }"#;
    fs::write(installed.folder.path().join("settings.json"), settings).unwrap();
    let window = installed.window(Ok(Installation::AppImage(installed.app())), cx);
    pass(Duration::from_secs(11), cx);
    window.open_note("Note.md", cx);
    let note = window
        .vault(cx)
        .read_with(cx, |vault, _| vault.vault().location().join("Note.md"));
    fs::set_permissions(note, Permissions::from_mode(0o444)).unwrap();
    window.typed("last words", cx);
    cx.update(|cx| {
        cx.reset_prompt_builder();
        Updater::of(cx).update(cx, Updater::restart);
    });
    cx.run_until_parked();
    cx.simulate_prompt_answer("Keep Open");
    cx.run_until_parked();

    cx.update(|cx| cx.shutdown());
    assert_eq!(installed.content(), b"old");
}

#[gpui::test]
fn a_version_that_did_not_install_does_not_try_again_by_itself(cx: &mut TestAppContext) {
    let installed = Installed::new();
    let installation = Ok(Installation::AppImage(installed.app()));
    let before = updates(installed.folder.path(), installation.clone());
    let update = before.check(UpdateChannel::Stable).unwrap().unwrap();
    let ready = before.prepare(&update, |_, _| {}).unwrap();
    let waiting = installed
        .folder
        .path()
        .join(".Pitaya.AppImage.1.3.0.update");
    fs::remove_file(waiting).unwrap();
    ready.install(false).unwrap_err();

    let window = installed.window(installation, cx);
    pass(Duration::from_secs(11), cx);
    assert!(window.shows("update-status", cx));
    cx.update(|cx| cx.shutdown());
    assert_eq!(installed.content(), b"old");
}

#[gpui::test]
fn nothing_is_asked_of_the_web_without_consent(cx: &mut TestAppContext) {
    let installed = Installed::new();
    let settings = r#"{ "updates": { "autoCheck": false } }"#;
    fs::write(installed.folder.path().join("settings.json"), settings).unwrap();
    let window = installed.window(Err(Obstacle::Foreign), cx);
    pass(Duration::from_secs(24 * 60 * 60), cx);
    cx.update(|cx| {
        let updater = Updater::of(cx);
        assert!(matches!(updater.read(cx).state(), State::NotChecked));
        updater.update(cx, Updater::check);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let updater = Updater::of(cx);
        let state = updater.read(cx).state();
        assert!(matches!(state, State::Available(_, Obstacle::Foreign)));
    });
    assert!(window.shows("update-status", cx));
}

#[gpui::test]
fn a_new_version_shows_its_notes_once_and_keeps_no_tab(cx: &mut TestAppContext) {
    let installed = Installed::new();
    let folder = installed.folder.path();
    let installation = Ok(Installation::AppImage(installed.app()));
    let before = updates(folder, installation.clone());
    let update = before.check(UpdateChannel::Stable).unwrap().unwrap();
    let ready = before.prepare(&update, |_, _| {}).unwrap();
    ready.install(false).unwrap();

    let start = |cx: &mut App| {
        DeviceConfig::init(folder, cx);
        updates_ui::follow(version("1.3.0", folder, installation.clone()), cx).unwrap();
    };
    let window = TestWindow::new(&[("Note.md", "")], start, cx);
    window.open_note("Note.md", cx);
    let tabs = |cx: &mut TestAppContext| {
        window.update(cx, |workspace, _, cx| {
            let open = workspace.pane().read(cx).tab_ids().count();
            let session = workspace.session(cx);
            let pane = session.panes.values().next().unwrap();
            (open, pane.tabs.len())
        })
    };
    assert_eq!(tabs(cx), (2, 1));

    let next = version("1.3.0", folder, installation.clone());
    assert_eq!(next.start(), Start::default());
}
