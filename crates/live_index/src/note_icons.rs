use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, Subscription, WeakEntity};
use notes_index::Snapshot;
use properties::note_icon;
use workspace::{IdTaken, NoteIcons, OpenVault};

use crate::{Answered, IndexQuery, LiveIndex};

/// Tells every open vault which icons its notes have. Call it after [`init`](crate::init).
pub fn show_note_icons(cx: &mut App) -> Result<(), IdTaken> {
    cx.observe_new::<OpenVault>(|_, _, cx| {
        let vault = cx.entity();
        cx.defer(move |cx| {
            let icons = cx.new(|cx| VaultIcons::new(&vault, cx));
            // Goes away with the vault.
            cx.observe_release(&vault, move |_, _| drop(icons)).detach();
        });
    })
    .detach();
    Ok(())
}

struct VaultIcons {
    vault: WeakEntity<OpenVault>,
    _icons: Entity<IndexQuery<NoteIcons>>,
    _changes: [Subscription; 2],
}

impl VaultIcons {
    fn new(vault: &Entity<OpenVault>, cx: &mut Context<Self>) -> Self {
        let index = LiveIndex::of(vault, cx);
        let icons = cx.new(|cx| IndexQuery::new(&index, icons, cx));
        icons.update(cx, IndexQuery::refresh);
        Self {
            _changes: [
                cx.observe(&icons, |_, icons, cx| icons.update(cx, IndexQuery::refresh)),
                cx.subscribe(&icons, |this, icons, _: &Answered, cx| {
                    let icons = icons.read(cx).latest().cloned().unwrap_or_default();
                    this.vault
                        .update(cx, |vault, cx| vault.set_note_icons(icons, cx))
                        .ok();
                }),
            ],
            vault: vault.downgrade(),
            _icons: icons,
        }
    }
}

fn icons(notes: &Snapshot) -> NoteIcons {
    let icons = notes.notes();
    let icons = icons.filter_map(|(path, note)| {
        Some((
            path.clone(),
            note_icon(note.properties())?.to_owned().into(),
        ))
    });
    Arc::new(icons.collect())
}
