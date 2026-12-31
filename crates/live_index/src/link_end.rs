use gpui::{App, Entity, Task};
use notes_index::{LinkSyntax, Snapshot, new_note_path};
use vault::VaultPath;
use workspace::{FileLink, LinkEnd, OpenVault};

use crate::LiveIndex;

fn follow(notes: &Snapshot, link: &FileLink, source: &VaultPath) -> Option<VaultPath> {
    let path = match link {
        FileLink::Name(name) => notes.follow_wiki_link(name, source),
        FileLink::Path(path) => notes.follow_path(path, source),
    };
    path.cloned()
}

/// The file that a link leads to. A link only leads nowhere when the index has everything that the
/// vault reported.
pub fn find(
    link: FileLink,
    source: VaultPath,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> Task<LinkEnd> {
    let index = LiveIndex::of(vault, cx);
    let known = index.read(cx).snapshot();
    let known = known.and_then(|notes| follow(notes, &link, &source));
    if let Some(path) = known.filter(|path| vault.read(cx).files().contains(path)) {
        return Task::ready(LinkEnd::File(path));
    }
    let settled = index.update(cx, |index, _| index.settled());
    cx.spawn(async move |_| {
        let notes = match settled.await {
            Ok(notes) => notes,
            Err(error) => {
                log::error!("a link was not followed: {error}");
                return LinkEnd::Missing(None);
            }
        };
        if let Some(path) = follow(&notes, &link, &source) {
            return LinkEnd::File(path);
        }
        LinkEnd::Missing(match &link {
            FileLink::Name(name) => new_note_path(LinkSyntax::Wiki, name, &source),
            FileLink::Path(path) => new_note_path(LinkSyntax::Markdown, path, &source),
        })
    })
}
