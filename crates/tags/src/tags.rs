//! The colors of the tags of a vault, for both apps.

use std::collections::BTreeMap;

use language::{Text, tr};
use properties::StoredSchema;
use serde::Deserialize;
use vault::{StatePath, StatePathError, Vault, VaultPath};

language::translations!();

/// Where each device kept its own colors before the vault shared them.
const LOCAL_STATE: &str = "local.json";

/// The colors that a tag can have, as the user reads them and as the file has them.
pub const COLORS: [(Text, &str); 9] = [
    (tr!("Red"), "#ef4444"),
    (tr!("Orange"), "#f97316"),
    (tr!("Yellow"), "#f59e0b"),
    (tr!("Green"), "#22c55e"),
    (tr!("Teal"), "#14b8a6"),
    (tr!("Blue"), "#3b82f6"),
    (tr!("Purple"), "#a855f7"),
    (tr!("Pink"), "#ec4899"),
    (tr!("Gray"), "#78716c"),
];

/// The color of each tag, which is in lower case.
pub type TagColors = BTreeMap<String, String>;

#[derive(Debug, thiserror::Error)]
pub enum ColorError {
    #[error(transparent)]
    Path(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error("{}", tr!("you can only view this vault"))]
    ReadOnly,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    tag_colors: TagColors,
}

fn shared_file() -> Result<StatePath, StatePathError> {
    StatePath::parse(StoredSchema::PATH)
}

fn local_colors(vault: &Vault) -> Result<TagColors, ColorError> {
    let state: Option<LocalState> = vault.read_state(&StatePath::parse(LOCAL_STATE)?)?;
    Ok(state.unwrap_or_default().tag_colors)
}

/// The colors that the vault shares, or those of this device while it shares none.
pub fn read_colors(vault: &Vault) -> Result<TagColors, ColorError> {
    let shared: Option<StoredSchema> = vault.read_state(&shared_file()?)?;
    match shared.and_then(|shared| shared.tag_colors()) {
        Some(colors) => Ok(colors),
        None => local_colors(vault),
    }
}

/// Whether the file with the colors is at or below a path that changed.
pub fn holds_colors(changed: &VaultPath) -> bool {
    shared_file().is_ok_and(|file| file.as_vault_path().is_within(changed))
}

/// Whether this person may choose colors, which count for everyone in the vault.
pub fn may_change_colors(vault: &Vault) -> bool {
    shared_file().is_ok_and(|file| vault.may_share(&file))
}

/// Changes the colors that the vault shares. The first change shares those of this device too.
/// `change` runs again when sync changed the file meanwhile.
pub fn change_colors(
    vault: &Vault,
    change: impl Fn(&mut TagColors),
) -> Result<TagColors, ColorError> {
    if !may_change_colors(vault) {
        return Err(ColorError::ReadOnly);
    }
    let local = local_colors(vault)?;
    let changed = vault.update_state(&shared_file()?, |shared: &mut StoredSchema| {
        let mut colors = shared.tag_colors().unwrap_or_else(|| local.clone());
        change(&mut colors);
        shared.set_tag_colors(colors.clone());
        colors
    })?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use merge::{Merge, merge_file};
    use pretty_assertions::assert_eq;
    use properties::{Label, NewProperty, PropertyType, PropertyTypes};
    use tempfile::TempDir;

    use super::*;

    const SHARED: &str = ".pitaya/schema/properties.json";

    fn device(local: &str) -> (TempDir, Vault) {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join(".pitaya")).unwrap();
        fs::write(folder.path().join(".pitaya/local.json"), local).unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        (folder, vault)
    }

    fn paint(vault: &Vault, tag: &str, color: &str) {
        change_colors(vault, |colors| {
            colors.insert(tag.to_owned(), color.to_owned());
        })
        .unwrap();
    }

    #[test]
    fn colors_chosen_on_two_devices_both_stay() {
        let (desk, desktop) = device(r##"{"tagColors": {"old": "#111111"}}"##);
        let (pocket, phone) = device(r##"{"searchHistory": ["a"]}"##);
        assert_eq!(read_colors(&desktop).unwrap()["old"], "#111111");

        paint(&desktop, "work", "#ef4444");
        paint(&phone, "home", "#3b82f6");
        let types = PropertyTypes::default();
        let schema = StatePath::parse(StoredSchema::PATH).unwrap();
        phone
            .update_state(&schema, |file: &mut StoredSchema| {
                file.edit(&types, |schema, types, factory| {
                    let new = NewProperty {
                        name: Label::parse("Status").unwrap(),
                        kind: PropertyType::parse("text"),
                        key: None,
                    };
                    schema.define(new, types, factory)
                })
                .unwrap();
            })
            .unwrap();

        let [ours, theirs] = [&desk, &pocket].map(|it| fs::read(it.path().join(SHARED)).unwrap());
        let Merge::Clean(merged) = merge_file(SHARED, Some(b"{}"), &ours, &theirs) else {
            panic!("the files were not joined");
        };
        fs::write(desk.path().join(SHARED), &merged).unwrap();
        let colors = read_colors(&desktop).unwrap();
        let tags: Vec<_> = colors.keys().map(String::as_str).collect();
        assert_eq!(tags, ["home", "old", "work"]);
        let file: Option<StoredSchema> = desktop.read_state(&schema).unwrap();
        assert_eq!(file.unwrap().read(&types).unwrap().properties().len(), 1);
    }

    #[test]
    fn who_only_views_the_vault_changes_no_color() {
        let (_folder, vault) = device("{}");
        vault.set_permission(Some(|_: &VaultPath| false));
        assert!(!may_change_colors(&vault));
        let change = change_colors(&vault, |colors| colors.clear());
        assert!(matches!(change, Err(ColorError::ReadOnly)));
    }
}
