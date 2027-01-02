//! The import from Logseq. What Logseq writes is known only to the crate `logseq`.

use std::{path::PathBuf, sync::Arc};

use gpui::{AppContext, AsyncWindowContext, Context, PathPromptOptions, WeakEntity, Window};
use logseq::{Source, import};
use workspace::Workspace;

use crate::{apps::OtherApp, import_dialog::Coming, job::Origin, parts};

const FAILURE: &str = "The Graph Was Not Imported";

/// Asks for the folder of a graph.
pub(crate) fn start(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose Graph".into()),
    };
    parts::choose(options, FAILURE, open, window, cx);
}

async fn open(folder: PathBuf, workspace: WeakEntity<Workspace>, mut cx: AsyncWindowContext) {
    let vault = workspace.read_with(&cx, |workspace, cx| {
        workspace.vault().read(cx).vault().location().to_owned()
    });
    let Ok(vault) = vault else {
        return;
    };
    let read = cx.background_spawn(async move { Source::read(&folder, &vault) });
    let source = match read.await {
        Ok(source) => Arc::new(source),
        Err(error) => {
            workspace
                .update(&mut cx, |workspace, cx| {
                    workspace.report(FAILURE, &error, cx);
                })
                .ok();
            return;
        }
    };
    let coming = Coming {
        app: OtherApp::Logseq,
        name: source.name().to_owned(),
        notes: source.note_count(),
        others: source.attachment_count(),
        about: "Each page becomes a note, which stays a list. Tasks, tags, properties, files and \
                references to blocks come along.",
        folder: source.name().to_owned(),
        origin: Origin {
            record: "logseq",
            source: source.id(),
        },
        import: Arc::new(move |target| import(&source, target)),
    };
    coming.ask(&workspace, &mut cx).await;
}
