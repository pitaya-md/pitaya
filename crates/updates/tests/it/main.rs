#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    collections::BTreeMap,
    env::consts,
    fs,
    io::{self, Cursor, Read},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use base64ct::{Base64, Encoding};
use pretty_assertions::assert_eq;
use rustls::{
    SignatureScheme, crypto::aws_lc_rs::sign::any_eddsa_type, pki_types::PrivatePkcs8KeyDer,
    sign::SigningKey,
};
use serde_json::{Value, json};
use settings::UpdateChannel::{self, Beta, Stable};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use updates::{Answer, Installation, Obstacle, Source, Start, UpdateError, Updates, Web, WebError};
use url::Url;

const RELEASES: &str = "https://github.com/ana/pitaya/releases";
const LIST: &str = "https://api.github.com/repos/ana/pitaya/releases?per_page=10";
const PACKAGE: &[u8] = b"the new version of the app";

/// An Ed25519 key that is the same for the same number.
fn key(number: u8) -> Arc<dyn SigningKey> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend([number; 32]);
    any_eddsa_type(&PrivatePkcs8KeyDer::from(der)).unwrap()
}

fn sign(key: &dyn SigningKey, message: &[u8]) -> String {
    let signer = key.choose_scheme(&[SignatureScheme::ED25519]).unwrap();
    Base64::encode_string(&signer.sign(message).unwrap()) + "\n"
}

/// The files of a server. The line breaks after `breaks_after` bytes of a package.
#[derive(Default)]
struct FakeWeb {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    breaks_after: Mutex<Option<u64>>,
    asked_from: Mutex<Vec<u64>>,
}

struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::ConnectionReset.into())
    }
}

impl Web for FakeWeb {
    fn get(&self, address: &Url, from: u64) -> Result<Answer, WebError> {
        self.asked_from.lock().unwrap().push(from);
        let files = self.files.lock().unwrap();
        let file = files.get(address.as_str());
        let file = file.ok_or_else(|| WebError::Status(address.clone(), 404))?;
        let rest = Cursor::new(file[from as usize..].to_vec());
        let is_package = address.path().ends_with(".AppImage");
        let breaks_after = self.breaks_after.lock().unwrap().filter(|_| is_package);
        let body: Box<dyn Read + Send> = match breaks_after {
            Some(bytes) => Box::new(rest.take(bytes).chain(Broken)),
            None => Box::new(rest),
        };
        Ok(Answer {
            is_rest: from > 0,
            body,
        })
    }
}

/// An app that is an AppImage, and a server with versions of it.
struct Computer {
    web: Arc<FakeWeb>,
    folder: TempDir,
}

impl Computer {
    fn new() -> Self {
        let computer = Self {
            web: Arc::default(),
            folder: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(computer.folder.path().join("apps")).unwrap();
        fs::write(computer.app(), "old").unwrap();
        computer
    }

    fn app(&self) -> PathBuf {
        self.folder.path().join("apps/Pitaya.AppImage")
    }

    fn updates(&self, current: &str) -> Updates {
        self.updates_of(current, Ok(Installation::AppImage(self.app())))
    }

    fn updates_of(&self, current: &str, installation: Result<Installation, Obstacle>) -> Updates {
        let public = Base64::encode_string(key(1).public_key().unwrap().as_ref());
        Updates::new(
            Source::new("ana/pitaya", &public).unwrap(),
            self.web.clone(),
            installation,
            self.folder.path(),
            current.parse().unwrap(),
        )
    }

    fn serve(&self, address: String, content: impl Into<Vec<u8>>) {
        let mut files = self.web.files.lock().unwrap();
        files.insert(address, content.into());
    }

    /// Puts a version on the server, signed with the key of that number.
    fn release(&self, manifest: &Value, signer: u8) {
        let text = manifest.to_string();
        let latest = format!("{RELEASES}/latest/download/pitaya-update.json");
        self.serve(
            format!("{latest}.sig"),
            sign(&*key(signer), text.as_bytes()),
        );
        self.serve(latest, text);
        self.serve(package_address(manifest), PACKAGE);
    }

    fn files(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join(folder)).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }
}

fn platform() -> &'static str {
    match consts::ARCH {
        "aarch64" => "linux-arm64",
        _ => "linux-x64",
    }
}

fn manifest(version: &str, channel: UpdateChannel) -> Value {
    let digest = Sha256::digest(PACKAGE);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let package = json!({
        "type": "appimage",
        "url": format!("{RELEASES}/download/v{version}/Pitaya.AppImage"),
        "sha256": digest,
        "size": PACKAGE.len(),
    });
    json!({
        "version": version,
        "channel": if channel == Beta { "beta" } else { "stable" },
        "releasedAt": "2026-12-26T10:00:00.000Z",
        "notes": "Better",
        "platforms": { platform(): package },
    })
}

fn package_address(manifest: &Value) -> String {
    let address = &manifest["platforms"][platform()]["url"];
    address.as_str().unwrap().to_owned()
}

#[test]
fn a_new_version_replaces_the_app() {
    let computer = Computer::new();
    computer.release(&manifest("1.10.0", Stable), 1);
    let updates = computer.updates("1.2.0");
    let update = updates.check(Stable).unwrap().unwrap();
    assert_eq!(update.version.to_string(), "1.10.0");
    assert_eq!(update.page.as_str(), format!("{RELEASES}/tag/v1.10.0"));
    assert_eq!(updates.obstacle(&update), None);

    let ready = updates.prepare(&update, |_, _| {}).unwrap();
    assert_eq!(fs::read(computer.app()).unwrap(), b"old");
    ready.install(false).unwrap();
    assert_eq!(fs::read(computer.app()).unwrap(), PACKAGE);
    let mode = fs::metadata(computer.app()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);

    let updates = computer.updates("1.10.0");
    assert_eq!(updates.start().notes.as_deref(), Some("Better"));
    assert_eq!(updates.start(), Start::default());
    assert_eq!(updates.check(Stable).unwrap(), None);
    assert_eq!(computer.files("apps"), ["Pitaya.AppImage"]);
    let own = computer.files("updates");
    assert_eq!(computer.files(&format!("updates/{}", own[0])).len(), 0);
}

#[test]
fn a_failed_installation_is_told_at_the_next_start() {
    let computer = Computer::new();
    computer.release(&manifest("1.10.0", Stable), 1);
    let updates = computer.updates("1.2.0");
    let update = updates.check(Stable).unwrap().unwrap();
    let ready = updates.prepare(&update, |_, _| {}).unwrap();
    for name in computer.files("apps") {
        if name != "Pitaya.AppImage" {
            fs::remove_file(computer.app().with_file_name(name)).unwrap();
        }
    }
    ready.install(false).unwrap_err();
    assert_eq!(fs::read(computer.app()).unwrap(), b"old");

    let updates = computer.updates("1.2.0");
    let (version, _) = updates.start().failure.unwrap();
    assert_eq!(version, update.version);
    let ready = updates.prepare(&update, |_, _| {}).unwrap();
    ready.install(false).unwrap();
    assert_eq!(computer.updates("1.10.0").start().failure, None);
}

#[test]
fn only_a_genuine_manifest_is_used() {
    let computer = Computer::new();
    let check = || computer.updates("1.2.0").check(Stable);

    computer.release(&manifest("1.3.0", Stable), 2);
    assert!(matches!(check(), Err(UpdateError::Signature)));
    computer.release(&manifest("1.3.0", Stable), 1);
    let latest = format!("{RELEASES}/latest/download/pitaya-update.json");
    computer.serve(latest, manifest("9.0.0", Stable).to_string());
    assert!(matches!(check(), Err(UpdateError::Signature)));

    for beta in [manifest("1.3.0", Beta), manifest("1.3.0-beta.1", Stable)] {
        computer.release(&beta, 1);
        assert!(matches!(check(), Err(UpdateError::Manifest(_))));
    }
    for address in [
        "https://github.com/eve/pitaya/releases/download/v1.3.0/a.AppImage",
        "https://github.com/ana/pitaya/releases/download/../../../../eve/a.AppImage",
        "http://github.com/ana/pitaya/releases/download/v1.3.0/a.AppImage",
        "https://github.com@eve.example/ana/pitaya/releases/download/v1.3.0/a.AppImage",
    ] {
        let mut manifest = manifest("1.3.0", Stable);
        manifest["platforms"][platform()]["url"] = address.into();
        computer.release(&manifest, 1);
        assert!(
            matches!(check(), Err(UpdateError::Manifest(_))),
            "{address}"
        );
    }

    computer.release(&manifest("1.1.0", Stable), 1);
    assert_eq!(check().unwrap(), None);
}

#[test]
fn a_beta_comes_from_the_newest_release_that_has_one() {
    let computer = Computer::new();
    let text = manifest("1.3.0-beta.2", Beta).to_string();
    let address = format!("{RELEASES}/download/v1.3.0-beta.2/pitaya-update.json");
    let assets = json!([
        { "name": "pitaya-update.json", "browser_download_url": address },
        { "name": "pitaya-update.json.sig", "browser_download_url": format!("{address}.sig") },
    ]);
    computer.serve(format!("{address}.sig"), sign(&*key(1), text.as_bytes()));
    computer.serve(address, text);
    let releases = json!([
        { "draft": false, "assets": [] },
        { "draft": false, "assets": assets },
    ]);
    computer.serve(LIST.to_owned(), releases.to_string());

    let found = |current: &str, channel| {
        let update = computer.updates(current).check(channel).unwrap();
        update.map(|update| update.version.to_string())
    };
    assert_eq!(found("1.2.0", Beta).unwrap(), "1.3.0-beta.2");
    assert_eq!(found("1.3.0-beta.1", Stable).unwrap(), "1.3.0-beta.2");
    assert_eq!(found("1.3.0", Beta), None);
}

#[test]
fn a_download_goes_on_where_it_stopped() {
    let computer = Computer::new();
    computer.release(&manifest("1.3.0", Stable), 1);
    let update = computer.updates("1.2.0").check(Stable).unwrap().unwrap();
    *computer.web.breaks_after.lock().unwrap() = Some(10);
    let broken = computer.updates("1.2.0").prepare(&update, |_, _| {});
    assert!(matches!(broken, Err(UpdateError::Web(_))));

    *computer.web.breaks_after.lock().unwrap() = None;
    let updates = computer.updates("1.2.0");
    updates.start();
    let mut seen = Vec::new();
    let progress = |bytes, all| seen.push((bytes, all));
    updates.prepare(&update, progress).unwrap();
    let all = PACKAGE.len() as u64;
    assert_eq!(seen, [(10, all), (all, all)]);
    let asked_from = computer.web.asked_from.lock().unwrap().clone();
    assert_eq!(asked_from.last(), Some(&10));

    let ready = updates.prepare(&update, |_, _| {}).unwrap();
    assert_eq!(*computer.web.asked_from.lock().unwrap(), asked_from);
    ready.install(false).unwrap();
    assert_eq!(fs::read(computer.app()).unwrap(), PACKAGE);
}

#[test]
fn another_package_is_never_installed() {
    let computer = Computer::new();
    let manifest = manifest("1.3.0", Stable);
    computer.release(&manifest, 1);
    let updates = computer.updates("1.2.0");
    let update = updates.check(Stable).unwrap().unwrap();
    for package in [[PACKAGE, b"!"].concat(), vec![b'x'; PACKAGE.len()]] {
        computer.serve(package_address(&manifest), package);
        let prepared = updates.prepare(&update, |_, _| {});
        assert!(matches!(prepared, Err(UpdateError::Damaged)));
        assert_eq!(computer.files("apps"), ["Pitaya.AppImage"]);
    }
    assert_eq!(fs::read(computer.app()).unwrap(), b"old");
}

#[test]
fn files_of_others_stay() {
    let computer = Computer::new();
    computer.release(&manifest("1.3.0", Stable), 1);
    let updates = computer.updates("1.2.0");
    let update = updates.check(Stable).unwrap().unwrap();
    drop(updates.prepare(&update, |_, _| {}).unwrap());
    let own = format!("updates/{}", computer.files("updates")[0]);

    let others = [
        "1.0.0/note.md".to_owned(),
        "notes/a.md".to_owned(),
        "updates/1.0.0/a.md".to_owned(),
        format!("{own}/v1.0.0/a.md"),
        format!("{own}/a.md"),
        "apps/.Pitaya.AppImage.mine.update".to_owned(),
        "apps/.Pitaya.AppImage.old".to_owned(),
        "apps/1.0.0.update".to_owned(),
    ];
    let left = [
        format!("{own}/1.1.0/prepared"),
        "apps/.Pitaya.AppImage.1.1.0.update.part".to_owned(),
    ];
    let folder = computer.folder.path();
    for file in others.iter().chain(&left) {
        fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
        fs::write(folder.join(file), "").unwrap();
    }
    updates.start();
    for file in others {
        assert!(folder.join(&file).exists(), "{file}");
    }
    for file in left {
        assert!(!folder.join(&file).exists(), "{file}");
    }
    assert!(folder.join(own).join("1.3.0/prepared").exists());
}

#[test]
fn only_one_process_at_a_time_changes_the_app() {
    let computer = Computer::new();
    computer.release(&manifest("1.3.0", Stable), 1);
    let (first, second) = (computer.updates("1.2.0"), computer.updates("1.2.0"));
    let update = first.check(Stable).unwrap().unwrap();
    let ready = first.prepare(&update, |_, _| {}).unwrap();
    let refused = second.prepare(&update, |_, _| {});
    assert!(matches!(refused, Err(UpdateError::Busy)));
    computer.updates("1.4.0").start();
    ready.install(false).unwrap();
    assert_eq!(fs::read(computer.app()).unwrap(), PACKAGE);

    fs::write(computer.app(), "old").unwrap();
    let installed = std::thread::scope(|scope| {
        let threads = [0; 4].map(|_| {
            scope.spawn(|| {
                let updates = computer.updates("1.2.0");
                let mut installed = 0;
                for _ in 0..50 {
                    match updates.prepare(&update, |_, _| {}) {
                        Ok(ready) => {
                            ready.install(false).unwrap();
                            installed += 1;
                        }
                        Err(UpdateError::Busy) => {}
                        Err(error) => panic!("{error}"),
                    }
                    let app = fs::read(computer.app()).unwrap();
                    assert!(app == b"old" || app == PACKAGE);
                }
                installed
            })
        });
        threads.map(|thread| thread.join().unwrap())
    });
    assert!(installed.iter().sum::<i32>() > 0);
    assert_eq!(fs::read(computer.app()).unwrap(), PACKAGE);
    assert_eq!(computer.files("apps"), ["Pitaya.AppImage"]);
}

#[test]
fn an_app_that_something_else_installed_is_left_alone() {
    let computer = Computer::new();
    computer.release(&manifest("1.3.0", Stable), 1);
    let updates = computer.updates_of("1.2.0", Err(Obstacle::Foreign));
    let update = updates.check(Stable).unwrap().unwrap();
    assert_eq!(updates.obstacle(&update), Some(Obstacle::Foreign));
    let prepared = updates.prepare(&update, |_, _| {});
    assert!(matches!(
        prepared,
        Err(UpdateError::Blocked(Obstacle::Foreign))
    ));
}
