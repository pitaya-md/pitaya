use gpui::{App, AppContext, Context, Entity, Subscription};
use markdown_ui::LinkTarget;
use notes_index::Snapshot;
use vault::VaultPath;
use workspace::{IdTaken, NoteExtension, NoteExtensions, ShownNote};

use crate::LiveIndex;

/// Gives links another look in every note while they lead to no file of the vault. Call it after
/// [`init`](crate::init).
pub fn show_missing_links(cx: &mut App) -> Result<(), IdTaken> {
    let attach = |note, _: &mut _, cx: &mut App| MissingLinks::attach(note, cx);
    NoteExtensions::add(NoteExtension::new("missing-links", attach), cx)
}

struct MissingLinks {
    note: ShownNote,
    index: Entity<LiveIndex>,
    /// The revision of the index and the path of the note that the links were checked with.
    checked: Option<(u64, VaultPath)>,
    _subscriptions: [Subscription; 2],
}

impl MissingLinks {
    fn attach(note: ShownNote, cx: &mut App) -> Entity<Self> {
        let index = LiveIndex::of(&note.vault, cx);
        cx.new(|cx| {
            let mut this = Self {
                _subscriptions: [
                    cx.observe(&index, |this: &mut Self, _, cx| this.check(cx)),
                    cx.observe(&note.document, |this: &mut Self, _, cx| this.check(cx)),
                ],
                note,
                index,
                checked: None,
            };
            this.check(cx);
            this
        })
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let index = self.index.read(cx);
        let Some(notes) = index.snapshot().cloned() else {
            return;
        };
        let now = (index.revision(), self.note.document.read(cx).path().clone());
        if self.checked.as_ref() == Some(&now) {
            return;
        }
        let source = now.1.clone();
        self.checked = Some(now);
        self.note.preview.update(cx, |preview, cx| {
            preview.set_missing_links(move |link| is_missing(&notes, link, &source), cx);
        });
    }
}

/// Only the files on this computer decide, so a note that the user may not read counts as one that
/// does not exist.
fn is_missing(notes: &Snapshot, link: &LinkTarget, source: &VaultPath) -> bool {
    match link {
        LinkTarget::Note { name, .. } => notes.follow_wiki_link(name, source).is_none(),
        LinkTarget::Destination(address) => notes.is_missing_destination(address, source),
        LinkTarget::Tag(_) | LinkTarget::Footnote { .. } => false,
    }
}
