//! The import from Logseq. What Logseq writes is known only to the crate `logseq`.

use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use gpui::{AsyncWindowContext, Context, PathPromptOptions, WeakEntity, Window};
use logseq::{Source, import};
use workspace::Workspace;

use crate::{apps::OtherApp, import_dialog::Coming, job::Origin, parts};

const FAILURE: Text = tr!("The Graph Was Not Imported");

/// Asks for the folder of a graph.
pub(crate) fn start(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("Choose Graph").into()),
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
    let read = move || Source::read(&folder, &vault);
    let Some(source) = parts::read(FAILURE, read, &workspace, &mut cx).await else {
        return;
    };
    let coming = Coming {
        app: OtherApp::Logseq,
        name: source.name().to_owned(),
        notes: source.note_count(),
        others: source.attachment_count(),
        about: tr!(
            "Each page becomes a note, which stays a list. Tasks, tags, properties, files \
                    and references to blocks come along."
        ),
        folder: source.name().to_owned(),
        origin: Origin {
            record: "logseq",
            source: source.id(),
        },
        import: Arc::new(move |target| import(&source, target)),
    };
    coming.ask(&workspace, &mut cx).await;
}
