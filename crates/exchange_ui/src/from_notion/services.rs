use std::sync::Arc;

use gpui::{App, AppContext, AsyncWindowContext, Global, WeakEntity};
use jiff::Timestamp;
use notion_client::{Client, HttpWeb, Imports, Pace};
use secrets::{Keychain, services};
use settings_ui::DeviceConfig;
use workspace::Workspace;

/// How the import reaches an account of Notion, and where it keeps what comes from there.
#[derive(Clone)]
pub struct NotionServices {
    pub imports: Arc<Imports>,
    /// Makes what asks Notion, for a key. Most people never need one, so this is not for the start of
    /// the app.
    pub connect: Arc<dyn Fn(&str) -> Client>,
}

impl Global for NotionServices {}

/// Without a folder for the app, as in some tests, only the archive of an export can be imported.
pub(crate) fn init(cx: &mut App) {
    if !cx.has_global::<NotionServices>() && cx.has_global::<DeviceConfig>() {
        let folder = DeviceConfig::folder(cx).join("imports");
        let keychain = Keychain::new(services::IMPORT);
        cx.set_global(NotionServices {
            imports: Arc::new(Imports::new(folder, Arc::new(keychain))),
            connect: Arc::new(|key| Client::new(Arc::new(HttpWeb::new()), key, Pace::default())),
        });
    }
    let Some(services) = cx.try_global::<NotionServices>() else {
        return;
    };
    let imports = services.imports.clone();
    cx.background_spawn(async move {
        if let Err(error) = imports.clean_up(Timestamp::now()) {
            log::error!("an old import from Notion could not be removed: {error}");
        }
    })
    .detach();
}

/// Removes what came from the account, and the key, once the notes are written.
pub(super) async fn discard(
    imports: Arc<Imports>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) {
    let discarded = cx.background_spawn(async move { imports.discard() });
    if let Err(error) = discarded.await {
        workspace
            .update(cx, |workspace, cx| {
                workspace.report("The Key for Notion Was Not Removed", &error, cx);
            })
            .ok();
    }
}
