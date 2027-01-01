use gpui::{App, Entity, Task};
use note_edit::{EditError, edit_note};
use properties::{
    Factory, IdError, Label, PropertyDefinition, ResolvedProperty, ValueEdit, ValueEditError,
};
use vault::VaultPath;
use workspace::{ChangeWait, OpenVault, note_title};

use crate::{VaultProperties, VaultSchemaError};

#[derive(Debug, thiserror::Error)]
pub enum PropertyEditError {
    #[error(transparent)]
    Note(#[from] EditError<ValueEditError>),
    #[error(transparent)]
    Schema(#[from] VaultSchemaError),
    #[error(transparent)]
    Name(#[from] IdError),
}

/// Changes a property of a note and saves it. The user can undo it in an open note.
pub fn edit_property(
    vault: &Entity<OpenVault>,
    note: VaultPath,
    property: ResolvedProperty,
    edit: ValueEdit,
    cx: &mut App,
) -> Task<Result<(), PropertyEditError>> {
    let change = vault.update(cx, |vault, _| {
        vault.begin_change(note_title(&note), ChangeWait::Disk)
    });
    let changed = change_note(vault, note, property, edit, cx);
    cx.spawn(async move |_| {
        let changed = changed.await;
        if changed.is_err() {
            change.fail();
        }
        changed
    })
}

fn change_note(
    vault: &Entity<OpenVault>,
    note: VaultPath,
    property: ResolvedProperty,
    edit: ValueEdit,
    cx: &mut App,
) -> Task<Result<(), PropertyEditError>> {
    let properties = VaultProperties::of(vault, cx);
    let vault = vault.clone();
    cx.spawn(async move |cx| {
        let edit = match (edit, property.definition()) {
            (ValueEdit::ChooseNew(name), Some(definition)) => {
                let name = Label::parse(&name)?;
                let id = definition.id.clone();
                let added = properties.update(cx, |properties, cx| {
                    let add = move |definition: &mut PropertyDefinition, factory: &mut Factory| {
                        definition.add_option(name.clone(), None, factory)
                    };
                    properties.change_property(id, add, cx)
                });
                ValueEdit::Choose(added.await?.to_string())
            }
            (edit, _) => edit,
        };
        let (schema, types) = properties.read_with(cx, |properties, _| {
            (properties.schema().clone(), properties.types().clone())
        });
        let plan = move |source: &str| {
            let patch = edit.patch(source, &property, &schema, &types)?;
            Ok((patch, ()))
        };
        Ok(edit_note(&vault, &note, plan, cx).await?)
    })
}
