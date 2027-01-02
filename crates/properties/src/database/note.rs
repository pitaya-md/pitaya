use language::tr;
use markdown::{
    Frontmatter, FrontmatterError, Patch, PatchError, PropertyChange, Value, patch_frontmatter,
};

use super::{ConfigError, Database, DatabaseConfig, DatabaseNote};
use crate::{NoteEvent, PropertyMap, Timestamp, VaultSchema, system_changes};

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("{}", tr!("the note is not a database any more"))]
    NotADatabase,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Patch(#[from] PatchError),
}

/// Changes the settings in the text of a folder note. The patch is empty when nothing is different.
pub fn change_settings(
    source: &str,
    edit: impl FnOnce(&mut DatabaseConfig),
) -> Result<Patch, SettingsError> {
    let mut note = DatabaseNote::read(source).ok_or(SettingsError::NotADatabase)?;
    let before = note.config.clone();
    edit(&mut note.config);
    let has_changed = note.config != before;
    let change = has_changed.then(|| note.change()).transpose()?;
    Ok(patch_frontmatter(source, change.as_slice())?)
}

/// The text of a new row.
pub fn new_row_text(
    properties: &PropertyMap,
    body: &str,
    schema: &VaultSchema,
    now: &Timestamp,
) -> Result<String, PatchError> {
    let set = |(key, value): (&str, &Value)| PropertyChange::Set {
        key: key.to_owned(),
        value: value.clone(),
    };
    let mut changes = system_changes(NoteEvent::Created, schema, properties, now, None);
    changes.extend(properties.iter().map(set));
    let mut text = patch_frontmatter("", &changes)?.apply("");
    if !body.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(body);
        text.push('\n');
    }
    Ok(text)
}

impl Database {
    /// The values and the text of a row, without the values that the app writes itself.
    pub fn template_of<'a>(
        &self,
        source: &'a str,
    ) -> Result<(PropertyMap, &'a str), FrontmatterError> {
        let body = Frontmatter::read(source).map_or(0, |frontmatter| frontmatter.range().end);
        let properties = PropertyMap::read(source)?.into_iter();
        let properties = properties.filter(|(key, _)| !self.is_read_only(key));
        Ok((properties.collect(), &source[body..]))
    }
}
