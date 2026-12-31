use std::sync::Arc;

use gpui::{App, Task};
use markdown::Frontmatter;
use properties::{
    BuiltInType, PropertyMap, PropertyType, VaultSchema,
    database::{DatabaseConfig, Preset, PresetNote, row_title},
};
use vault::VaultPath;

use crate::OpenDatabase;

const MOST_EXAMPLES: usize = 3;

/// A database as people can share it.
pub struct ShareableDatabase {
    pub folder: VaultPath,
    config: DatabaseConfig,
    schema: Arc<VaultSchema>,
    /// The first notes of the view that shows.
    examples: Vec<PresetNote>,
}

impl ShareableDatabase {
    pub fn examples(&self) -> impl Iterator<Item = &str> {
        self.examples.iter().map(|example| example.title.as_str())
    }

    /// The properties, the views and the row templates. No note goes with them without
    /// `has_examples`.
    pub fn preset(&self, has_examples: bool) -> Preset {
        let examples: &[_] = if has_examples { &self.examples } else { &[] };
        Preset::from_database(self.folder.name(), "", &self.config, &self.schema, examples)
    }
}

impl OpenDatabase {
    /// Nothing while the database is read.
    pub fn shareable(&self, cx: &App) -> Option<Task<Result<ShareableDatabase, vault::Error>>> {
        let ready = self.ready()?;
        let schema = ready.database.environment().schema.clone();
        let rows = ready.evaluation.rows().iter().take(MOST_EXAMPLES);
        let examples: Vec<_> = rows
            .filter_map(|id| {
                let properties = &ready.database.row(*id)?.properties;
                Some((ready.path(*id)?, known_values(properties, &schema)))
            })
            .collect();
        let (folder, mut config) = (self.folder().clone(), ready.database.config().clone());
        // A view without columns shows what its notes have, and they stay here.
        for view in config.views.iter_mut() {
            let columns = ready.database.columns(view).into_iter();
            let columns = columns.map(|column| column.key().to_owned()).collect();
            view.columns = columns;
        }
        let read = move |vault: &vault::Vault| {
            let examples = examples.into_iter().map(|(path, properties)| {
                let text = vault.read(&path)?.text;
                let start = Frontmatter::read(&text).map_or(0, |block| block.range().end);
                Ok(PresetNote {
                    title: row_title(path.as_str()).to_owned(),
                    properties,
                    body: text[start..].trim().to_owned(),
                })
            });
            Ok(ShareableDatabase {
                folder,
                config,
                schema,
                examples: examples.collect::<Result<_, vault::Error>>()?,
            })
        };
        Some(self.vault().read(cx).run(read, cx))
    }
}

/// The values of properties that the vault defines, without what the app writes by itself.
fn known_values(properties: &PropertyMap, schema: &VaultSchema) -> PropertyMap {
    let is_known = |key: &str| {
        let kind = schema.get(key).map(|definition| &definition.kind);
        kind.is_some_and(|kind| {
            !matches!(
                kind,
                PropertyType::BuiltIn(
                    BuiltInType::CreatedTime
                        | BuiltInType::CreatedBy
                        | BuiltInType::LastEditedTime
                        | BuiltInType::LastEditedBy
                        | BuiltInType::Id
                )
            )
        })
    };
    let values = properties.iter().filter(|(key, _)| is_known(key));
    values
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect()
}
