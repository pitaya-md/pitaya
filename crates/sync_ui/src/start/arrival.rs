use std::path::{Path, PathBuf};

use gpui::{App, AppContext, Context, SharedString, Task, Window};
use sync::wire::RemoteVault;
use sync_client::{Client, Error};
use sync_engine::{
    Engine, EngineOptions, NoOpenNotes, Phase, Status, Sync,
    link::{self, Server},
};
use vault::Vault;
use workspace::AppStore;

use super::AccountStart;
use crate::{
    account_vaults::{DownloadError, download, folder_name},
    sentence,
    vault_sync::problem_summary,
};

/// A vault on its way to this computer, before it opens.
pub(super) struct Arrival {
    pub name: SharedString,
    folder: PathBuf,
    sync: Option<Sync>,
    pub status: Status,
    _follow: Task<()>,
}

/// A place where nothing is yet, named after the vault.
pub(super) fn free_folder(parent: &Path, vault: &RemoteVault) -> PathBuf {
    let name = folder_name(vault);
    let mut folder = parent.join(&name);
    let mut number = 2;
    while folder.exists() {
        folder = parent.join(format!("{name} {number}"));
        number += 1;
    }
    folder
}

/// Makes the folder of a vault. The app knows the folder from then on, also when the window closes
/// meanwhile, so nobody downloads the vault again beside it.
pub(super) fn make_folder(
    client: Client,
    server: Server,
    remote: RemoteVault,
    folder: PathBuf,
    cx: &App,
) -> Task<Result<(), DownloadError>> {
    let (tell, told) = async_channel::bounded(1);
    cx.spawn(async move |cx| {
        let place = folder.clone();
        let made = cx
            .background_spawn(async move { download(&client, &server, &remote, &place) })
            .await;
        if made.is_ok() {
            cx.update(|cx| AppStore::remember_vault(&folder, None, &folder, cx));
        }
        if tell.try_send(made).is_err() {
            log::info!("{} waits to be opened", folder.display());
        }
    })
    .detach();
    cx.background_spawn(async move { told.recv().await.unwrap_or(Err(Error::Closing.into())) })
}

/// Starts to fill the folder of a vault. Blocks.
pub(super) fn fill(client: &Client, folder: &Path) -> anyhow::Result<Sync> {
    let (vault, _events) = Vault::open(folder)?;
    let link = link::read(&vault)?;
    let files = link::open(&link, client, client.server())?;
    let engine = Engine::open(EngineOptions {
        vault,
        files,
        preferences: link.preferences,
        notes: Box::new(NoOpenNotes),
        uploads_at_once: 1,
    })?;
    Ok(Sync::start(engine)?)
}

impl Arrival {
    pub fn new(
        name: SharedString,
        folder: PathBuf,
        sync: Sync,
        window: &Window,
        cx: &Context<AccountStart>,
    ) -> Self {
        let changes = sync.changes();
        let follow = cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                let read = this.update(cx, |this, cx| {
                    if let super::Stage::Arriving(arrival) = &mut this.stage {
                        arrival.read_status();
                        cx.notify();
                    }
                });
                if read.is_err() {
                    return;
                }
            }
        });
        Self {
            name,
            folder,
            status: sync.status(),
            sync: Some(sync),
            _follow: follow,
        }
    }

    fn read_status(&mut self) {
        if let Some(sync) = &self.sync {
            self.status = sync.status();
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn is_here(&self) -> bool {
        self.status.phase == Phase::UpToDate
    }

    /// Why the notes do not come now.
    pub fn problem(&self) -> Option<SharedString> {
        match &self.status.phase {
            Phase::Interrupted { problem, .. } => Some(sentence(&problem_summary(problem).text)),
            _ => None,
        }
    }

    /// Two engines must not work on one folder, so the vault opens after this.
    pub fn end(&mut self) -> impl Future<Output = ()> + Send + 'static {
        let changes = self.sync.take().map(|sync| sync.changes());
        async move {
            if let Some(changes) = changes {
                while changes.recv().await.is_ok() {}
            }
        }
    }
}
