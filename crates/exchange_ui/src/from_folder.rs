//! The import of a folder with notes in Markdown, such as the one that Apple Notes exports.

use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use gpui::{AsyncWindowContext, Context, PathPromptOptions, WeakEntity, Window};
use import::Tree;
use workspace::Workspace;

use crate::{apps::OtherApp, import_dialog::Coming, job::Origin, parts};

const FAILURE: Text = tr!("The Folder Was Not Imported");

/// Asks for the folder that `app` made.
pub(crate) fn start(app: OtherApp, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("Choose Folder").into()),
    };
    let open = move |folder, workspace, cx| open(app, folder, workspace, cx);
    parts::choose(options, FAILURE, open, window, cx);
}

async fn open(
    app: OtherApp,
    folder: PathBuf,
    workspace: WeakEntity<Workspace>,
    mut cx: AsyncWindowContext,
) {
    let vault = workspace.read_with(&cx, |workspace, cx| {
        workspace.vault().read(cx).vault().location().to_owned()
    });
    let Ok(vault) = vault else {
        return;
    };
    let read = move || Tree::read_notes_for(&folder, &vault);
    let Some(tree) = parts::read(FAILURE, read, &workspace, &mut cx).await else {
        return;
    };
    let notes = tree.files.iter().filter(|file| file.path.is_markdown());
    let notes = notes.count();
    let coming = Coming {
        app,
        name: tree.name(),
        notes,
        others: tree.files.len() - notes,
        about: tr!(
            "Notes and files come as they are, in the same folders, with the links \
                    between them."
        ),
        folder: tree.name(),
        origin: Origin {
            record: "folder",
            source: tree.id(),
        },
        import: Arc::new(move |target| tree.bring(app.name(), target)),
    };
    coming.ask(&workspace, &mut cx).await;
}
