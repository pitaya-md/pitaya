use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, ensure};
use pitaya::measure::{self, Folder};
use sync::{SyncPreferences, wire::EncryptionMode};
use sync_client::SystemClock;
use sync_engine::{
    Engine, EngineOptions, NoOpenNotes, Phase, Sync,
    link::{self, Server},
};
use sync_test_server::TestServer;
use vault::Vault;

const UPLOADS_AT_ONCE: usize = 4;
const UPLOAD_PATIENCE: Duration = Duration::from_secs(60 * 60);
const LOCK_PATIENCE: Duration = Duration::from_secs(30);

/// Puts all files of the vault on a new server in this process, and gives its port.
pub fn upload(folder: &Folder) -> anyhow::Result<u16> {
    let url = TestServer::new(Arc::new(SystemClock)).listen()?.url;
    let port = url.rsplit(':').next().context("the server has no port")?;
    let port = port.parse()?;
    let server = measure::local_server(port)?;
    let client = measure::register(&measure::local_services(Some(port)), &server)?;

    let (vault, _events) = Vault::open(folder.vault())?;
    let files = link::create(
        &vault,
        &client,
        &Server::SelfHosted(server),
        "Vault",
        EncryptionMode::EndToEnd,
        None,
    )?;
    let sync = Sync::start(Engine::open(EngineOptions {
        vault: vault.clone(),
        files,
        preferences: SyncPreferences::default(),
        notes: Box::new(NoOpenNotes),
        uploads_at_once: UPLOADS_AT_ONCE,
    })?)?;
    let started = Instant::now();
    loop {
        let status = sync.status();
        if status.phase == Phase::UpToDate {
            break;
        }
        ensure!(
            started.elapsed() < UPLOAD_PATIENCE
                && !matches!(status.phase, Phase::Interrupted { .. }),
            "the vault did not reach the server: {status:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    eprintln!("uploaded in {:.1?}", started.elapsed());

    // The engine ends on its own thread and holds the lock of the folder until then.
    drop((sync, vault));
    let started = Instant::now();
    while let Err(error) = Vault::open(folder.vault()) {
        ensure!(started.elapsed() < LOCK_PATIENCE, error);
        thread::sleep(Duration::from_millis(50));
    }
    Ok(port)
}
