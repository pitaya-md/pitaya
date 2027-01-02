//! The import from Evernote. What Evernote writes is known only to the crate `evernote`.

use std::{path::PathBuf, sync::Arc};

use evernote::{Source, import};
use gpui::{AppContext, AsyncWindowContext, Context, PathPromptOptions, WeakEntity, Window};
use ui::{Toast, ToastKind};
use workspace::Workspace;

use crate::{apps::OtherApp, import_dialog::Coming, job::Origin, parts};

const FAILURE: &str = "The Export Was Not Imported";
/// Reading larger files takes long enough to wonder whether it goes on.
const LARGE: u64 = 100 << 20;

/// Asks for the files that Evernote made, one for each notebook.
pub(crate) fn start(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Choose Exports".into()),
    };
    parts::choose_all(options, FAILURE, open, window, cx);
}

async fn open(files: Vec<PathBuf>, workspace: WeakEntity<Workspace>, mut cx: AsyncWindowContext) {
    let sizes = files.iter().filter_map(|file| std::fs::metadata(file).ok());
    if sizes.map(|metadata| metadata.len()).sum::<u64>() > LARGE {
        workspace
            .update(&mut cx, |workspace, cx| {
                let text = "Reading the export from Evernote…";
                workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
            })
            .ok();
    }
    let read = cx.background_spawn(async move { Source::read(&files) });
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
    let name = source.name().map(str::to_owned);
    let coming = Coming {
        app: OtherApp::Evernote,
        name: name.unwrap_or_else(|| format!("{} notebooks", source.notebook_count())),
        notes: source.note_count(),
        others: source.attachment_count(),
        about: "Each notebook becomes a folder. Notes keep their dates, tags, tasks and files, and \
                the links between them.",
        folder: OtherApp::Evernote.name().to_owned(),
        // A notebook can come later than another, and a note that moved between them only once.
        origin: Origin {
            record: "evernote",
            source: String::new(),
        },
        import: Arc::new(move |target| import(&source, target)),
    };
    coming.ask(&workspace, &mut cx).await;
}
