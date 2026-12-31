use std::{borrow::Cow, sync::Arc};

use markdown::{Patch, PatchError, PropertyChange, Value, patch_frontmatter};

use crate::{BuiltInType, PropertyMap, PropertyType, Timestamp, VaultSchema};

/// Why the app is about to write a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteEvent {
    Created,
    Duplicated,
    Saved,
}

/// What the server knows about a note.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteSource {
    /// The server has the last version, so its facts win over those in the note.
    pub is_authoritative: bool,
    pub created_at: Option<String>,
    pub created_by: Option<String>,
    pub last_edited_at: Option<String>,
    pub last_edited_by: Option<String>,
}

/// The system properties to write for `event`.
///
/// A new note only gets its creation time. The edit time and the editor change only in notes that
/// already have them. The editor stays when nobody knows who `actor` is.
pub fn system_changes(
    event: NoteEvent,
    schema: &VaultSchema,
    properties: &PropertyMap,
    now: &Timestamp,
    actor: Option<&str>,
) -> Vec<PropertyChange> {
    let set = |kind: BuiltInType, text: &str| {
        schema.first_of(kind).map(|definition| PropertyChange::Set {
            key: definition.key.to_string(),
            value: Value::String(text.to_owned()),
        })
    };
    let has = |kind| {
        schema
            .first_of(kind)
            .is_some_and(|definition| properties.contains_key(definition.key.as_str()))
    };
    let writes = match event {
        NoteEvent::Created | NoteEvent::Duplicated => vec![(
            BuiltInType::CreatedTime,
            Some(now.as_str()),
            event == NoteEvent::Duplicated || !has(BuiltInType::CreatedTime),
        )],
        NoteEvent::Saved => vec![
            (
                BuiltInType::LastEditedTime,
                Some(now.as_str()),
                has(BuiltInType::LastEditedTime),
            ),
            (
                BuiltInType::LastEditedBy,
                actor,
                has(BuiltInType::LastEditedBy),
            ),
        ],
    };
    writes
        .into_iter()
        .filter(|(_, _, applies)| *applies)
        .filter_map(|(kind, text, _)| set(kind, text?))
        .collect()
}

/// What the app itself writes into the notes of a vault.
#[derive(Clone, Debug, Default)]
pub struct NoteStamps {
    pub schema: Arc<VaultSchema>,
    /// Who edits on this computer, if anyone knows.
    pub author: Option<String>,
}

impl NoteStamps {
    /// The change to the text of a note that `event` asks for.
    pub fn patch(
        &self,
        event: NoteEvent,
        source: &str,
        now: &Timestamp,
    ) -> Result<Patch, PatchError> {
        let kinds: &[_] = match event {
            NoteEvent::Created | NoteEvent::Duplicated => &[BuiltInType::CreatedTime],
            NoteEvent::Saved => &[BuiltInType::LastEditedTime, BuiltInType::LastEditedBy],
        };
        if kinds
            .iter()
            .all(|kind| self.schema.first_of(*kind).is_none())
        {
            return Ok(Patch::default());
        }
        let properties = PropertyMap::read(source)?;
        let author = self.author.as_deref();
        let changes = system_changes(event, &self.schema, &properties, now, author);
        patch_frontmatter(source, &changes)
    }
}

/// The value to show for a property. System properties also come from the server.
pub fn system_value<'a>(
    kind: &PropertyType,
    current: Option<&'a Value>,
    source: &NoteSource,
) -> Option<Cow<'a, Value>> {
    let PropertyType::BuiltIn(kind) = kind else {
        return current.map(Cow::Borrowed);
    };
    let known = match kind {
        BuiltInType::CreatedTime => &source.created_at,
        BuiltInType::CreatedBy => &source.created_by,
        BuiltInType::LastEditedTime => &source.last_edited_at,
        BuiltInType::LastEditedBy => &source.last_edited_by,
        _ => return current.map(Cow::Borrowed),
    };
    let current = current.filter(|value| **value != Value::Null);
    match known {
        Some(known) if source.is_authoritative || current.is_none() => {
            Some(Cow::Owned(Value::String(known.clone())))
        }
        _ => current.map(Cow::Borrowed),
    }
}
