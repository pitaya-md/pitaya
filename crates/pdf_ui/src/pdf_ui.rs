//! PDF files in a tab and inside of notes.
//!
//! The `pdf` crate reads a file in a process of its own. A [`PdfDocument`] talks to that process, so
//! that all places that show a file share one, and nothing here waits for it.

mod accessible;
mod document;
mod embed;
mod find;
mod layout;
mod sidebar;
mod view;

use editor::actions::{Copy, SelectAll};
use gpui::{App, AppContext, Global, KeyBinding, Task};
use language::tr;
use markdown_ui::actions::{Find, FindNext, FindPrevious};
use pdf::Launch;
use ui::IconName;
use vault::VaultPath;
use workspace::{IdTaken, ItemKind, ItemKinds, NoteExtension, NoteExtensions};

pub use document::{Outline, PdfDocument, State, Wants};
pub use embed::{PdfEmbed, PdfEmbeds};
pub use layout::{PageLayout, Place, Zoom};
pub use sidebar::{Contents, Sidebar, SidebarEvent};
pub use view::PdfView;

language::translations!();

const KEY_CONTEXT: &str = "PdfView";

/// How the process that reads files starts. Without it no file shows, because only the program knows
/// whether it can be that process.
#[derive(Clone)]
pub struct PdfLaunch(pub Launch);

impl Global for PdfLaunch {}

fn is_pdf(path: &str) -> bool {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

fn bind_keys(cx: &mut App) {
    macro_rules! bind_with_command {
        ($($keys:literal => $action:expr,)*) => {
            if cfg!(target_os = "macos") {
                cx.bind_keys([$(
                    KeyBinding::new(concat!("cmd-", $keys), $action, Some(KEY_CONTEXT)),
                )*]);
            } else {
                cx.bind_keys([$(
                    KeyBinding::new(concat!("ctrl-", $keys), $action, Some(KEY_CONTEXT)),
                )*]);
            }
        };
    }
    bind_with_command! {
        "f" => Find,
        "g" => FindNext,
        "shift-g" => FindPrevious,
        "c" => Copy,
        "a" => SelectAll,
    }
}

/// Adds the kind of tab, and the pages inside of notes. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    bind_keys(cx);
    row_list::init(cx);
    let kind = ItemKind::new(PdfView::KIND, "PDF", |request, window, cx| {
        let view = request.location.path.clone().map(|path| {
            let document = PdfDocument::of(&request.vault, &path, cx);
            cx.new(|cx| PdfView::new(document, &request.location.state, window, cx))
        });
        Task::ready(view.ok_or_else(|| NoFile.into()))
    });
    let kind = kind
        .icon(IconName::FileText)
        .opens(|path: &VaultPath| is_pdf(path.as_str()));
    ItemKinds::add(kind, cx)?;
    NoteExtensions::add(NoteExtension::new("pdf", PdfEmbeds::attach), cx)
}

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this tab has no file"))]
struct NoFile;
