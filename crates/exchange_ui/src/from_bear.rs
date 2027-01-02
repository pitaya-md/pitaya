//! The import from Bear. What Bear writes is known only to the crate `bear`.

use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use bear::{Source, import};
use gpui::{AsyncWindowContext, Context, PathPromptOptions, WeakEntity, Window};
use workspace::Workspace;

use crate::{apps::OtherApp, import_dialog::Coming, job::Origin, parts};

const FAILURE: Text = tr!("The Backup Was Not Imported");

/// Asks for a backup.
pub(crate) fn start(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr!("Choose Backup").into()),
    };
    parts::choose(options, FAILURE, open, window, cx);
}

async fn open(file: PathBuf, workspace: WeakEntity<Workspace>, mut cx: AsyncWindowContext) {
    let read = move || Source::read(&file);
    let Some(source) = parts::read(FAILURE, read, &workspace, &mut cx).await else {
        return;
    };
    let coming = Coming {
        app: OtherApp::Bear,
        name: source.name().to_owned(),
        notes: source.note_count(),
        others: source.attachment_count(),
        about: tr!(
            "Notes keep their dates, tags and files, and the links between them. Archived \
                    notes get a folder of their own, and the trash stays in Bear."
        ),
        folder: OtherApp::Bear.name().to_owned(),
        // Every backup has another name and the same notes.
        origin: Origin {
            record: "bear",
            source: String::new(),
        },
        import: Arc::new(move |target| import(&source, target)),
    };
    coming.ask(&workspace, &mut cx).await;
}
