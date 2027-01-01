use std::collections::HashSet;

use jiff::Zoned;
use properties::{
    BuiltInType, Factory, Label, NewProperty, PropertyDefinition, PropertyTypes, SchemaError,
    VaultSchema, title_case,
};
use settings::{DatePattern, ImageStorage, VaultSettings};
use templates::{Library, NewTemplate, TemplateError};
use vault::Vault;

use crate::{Attachments, DailyNotes, PropertyKind, Template};

/// Adds the templates whose names the vault does not have. Returns how many are new, and the id of
/// the one for daily notes.
pub fn add_templates(
    vault: Vault,
    templates: Vec<Template>,
    daily: Option<String>,
) -> Result<(usize, Option<String>), TemplateError> {
    let library = Library::new(vault);
    let known = library.templates()?;
    let mut ids: Vec<_> = known.into_iter().map(|it| (it.name, it.id)).collect();
    let names: HashSet<_> = ids.iter().map(|(name, _)| name.to_lowercase()).collect();
    let mut count = 0;
    for template in templates {
        if names.contains(&template.name.to_lowercase()) {
            continue;
        }
        let new = NewTemplate {
            name: template.name,
            body: template.body,
            file_name_pattern: Some("{{ note.title }}".to_owned()),
            ..NewTemplate::default()
        };
        let added = library.create(new, &Zoned::now())?;
        ids.push((added.name, added.id));
        count += 1;
    }
    let daily = daily.map(|name| name.to_lowercase());
    let daily = daily.and_then(|daily| {
        let mut ids = ids.into_iter();
        ids.find(|(name, _)| name.to_lowercase() == daily)
    });
    Ok((count, daily.map(|(_, id)| id)))
}

/// Defines the properties that the vault does not know. Returns how many are new.
pub fn add_properties(
    properties: &[(String, PropertyKind)],
    schema: &mut VaultSchema,
    types: &PropertyTypes,
    factory: &mut Factory<'_>,
) -> Result<usize, SchemaError> {
    let mut count = 0;
    for (key, kind) in properties {
        let Ok(key) = Label::parse(key) else {
            continue;
        };
        if schema.get(key.as_str()).is_some() {
            continue;
        }
        let kind = match kind {
            PropertyKind::Text => BuiltInType::Text,
            PropertyKind::Number => BuiltInType::Number,
            PropertyKind::Checkbox => BuiltInType::Checkbox,
            PropertyKind::Date => BuiltInType::Date,
        };
        let new = NewProperty {
            name: Label::parse(&title_case(key.as_str())).unwrap_or_else(|_| key.clone()),
            kind: kind.into(),
            key: Some(key),
        };
        let definition = PropertyDefinition::new(new, schema, types, factory);
        schema.add(definition, types)?;
        count += 1;
    }
    Ok(count)
}

impl Attachments {
    pub fn apply_to(&self, settings: &mut VaultSettings) {
        let editor = &mut settings.editor;
        match self {
            Self::NextToNote => editor.image_storage = ImageStorage::NextToNote,
            Self::Folder(folder) if folder.is_root() => {
                editor.image_storage = ImageStorage::VaultRoot;
            }
            Self::Folder(folder) => {
                editor.image_storage = ImageStorage::Folder;
                editor.image_folder = folder.as_str().into();
            }
        }
    }
}

impl DailyNotes {
    /// `template` is the id that [`add_templates`] returned.
    pub fn apply_to(&self, settings: &mut VaultSettings, template: Option<&str>) {
        let own = &mut settings.daily_notes;
        own.folder = self.folder.as_str().into();
        own.format = DatePattern::new(&self.format).unwrap_or_default();
        own.template = template.unwrap_or_default().into();
    }
}
