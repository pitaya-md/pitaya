//! The text of the active note as plugins read and change it.

use editor::{Bias, ChangeSet, Editor, Selections, Snapshot};
use gpui::{Context, Entity};
use plugin_host::{EditorEdit, EditorState, HostError, HostResult, Selection, VaultPath};

/// The active note at one moment. A plugin's thread turns it into what the plugin gets, because
/// that copies the text.
pub(crate) struct ShownText {
    pub(crate) path: Option<VaultPath>,
    /// Another number for every other text.
    pub(crate) version: u64,
    pub(crate) text: Snapshot,
    pub(crate) selections: Selections,
    pub(crate) is_focused: bool,
}

impl ShownText {
    pub(crate) fn state(&self) -> EditorState {
        let selections = self.selections.iter().map(|selection| Selection {
            anchor: self.text.offset_to_utf16(selection.anchor),
            head: self.text.offset_to_utf16(selection.head),
        });
        EditorState {
            path: self.path.clone(),
            version: self.version,
            text: self.text.to_string(),
            selections: selections.collect(),
            focused: self.is_focused,
        }
    }
}

fn selections_in(text: &Snapshot, selections: &[Selection]) -> Option<Selections> {
    let offset = |units| text.clip_offset(text.offset_from_utf16(units), Bias::Left);
    let mut selections = selections
        .iter()
        .map(|selection| editor::Selection::new(offset(selection.anchor), offset(selection.head)));
    Some(Selections::new(selections.next()?, selections))
}

pub(crate) fn edit(
    editor: &Entity<Editor>,
    edit: &EditorEdit,
    cx: &mut Context<crate::Plugins>,
) -> HostResult<()> {
    let invalid = |error: editor::EditError| HostError::Invalid(error.to_string());
    editor.update(cx, |editor, cx| {
        let text = editor.buffer().read(cx).snapshot();
        let changes = edit.changes.iter().map(|change| {
            let range = text.offset_from_utf16(change.from)..text.offset_from_utf16(change.to);
            (range, change.insert.as_str())
        });
        let changes = ChangeSet::new(&text, changes).map_err(invalid)?;
        let wanted = edit
            .selections
            .as_deref()
            .and_then(|selections| selections_in(&text.apply(&changes), selections));
        let after = wanted.unwrap_or_else(|| {
            editor.selections().transform(|selection| {
                editor::Selection::new(
                    changes.map_offset(selection.anchor, Bias::Right),
                    changes.map_offset(selection.head, Bias::Right),
                )
            })
        });
        if edit.changes.is_empty() {
            editor.set_selections(after, cx);
            return Ok(());
        }
        editor.apply(changes, after, cx).map_err(invalid)
    })
}
