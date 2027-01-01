use jiff::{Timestamp, tz::TimeZone};
use markdown::Value;
use properties::{
    Actor, Authors, BaseType, BuiltInType, Collation, Color, Factory, Label, NewProperty,
    NoteEvent, NoteSource, NoteStamps, OptionId, PropertyDefinition, PropertyMap, PropertyType,
    PropertyTypes, ResolvedProperty, SchemaError, StoredSchema, ValueEdit, VaultSchema,
    database::Database, database::is_row_path, from_json, is_empty, observe_lists,
    observe_properties, property_link, system_value, tag_list, title_case, value_list,
    visible_properties,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use vault::{StatePath, VaultPath};

use crate::{
    CoreError, FileOrigin, OpenVault,
    error::{failed, json, read, refused},
    open_vault::{milliseconds, parse},
    reader::Reader,
    vault_databases::{Choice, choice, option_of},
};

const DATABASE: &str = "database";

/// Why the app writes a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoteWrite {
    Created,
    Duplicated,
    Saved,
}

/// What the text of a note does not say about its properties.
#[derive(Deserialize)]
struct Context {
    /// What [`OpenVault::shared_properties`] returned.
    shared: Vec<SharedProperty>,
    /// The keys that a person asked to see without a value.
    revealed: Vec<String>,
    /// What [`OpenVault::file_origin`] returned.
    origin: Option<FileOrigin>,
    reader: Reader,
}

/// A property of the database around a note.
#[derive(Serialize, Deserialize)]
struct SharedProperty {
    key: String,
    /// The type that its values have, for a key that the vault does not define.
    kind: String,
}

#[derive(Serialize)]
struct NoteProperties {
    /// What the block of the note shows, in this order.
    shown: Vec<ShownProperty>,
    /// What only the app writes.
    automatic: Vec<ShownProperty>,
    others: Vec<ShownProperty>,
}

/// A property with its value in one note.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownProperty {
    key: String,
    name: String,
    kind: String,
    kind_name: String,
    /// The type whose controls show it.
    base: &'static str,
    holds_many: bool,
    hides_empty: bool,
    /// In the order of the menus.
    options: Vec<Choice>,
    /// Whether the note has the key, also without a value.
    is_on_note: bool,
    /// One for each option, tag or person.
    values: Vec<Choice>,
    /// Empty without a value.
    text: String,
    /// What a field for text starts with.
    draft: String,
    /// What a tap on the value opens.
    link: Option<String>,
    is_checked: bool,
    day: Option<String>,
}

/// What a control does with a value.
#[derive(Deserialize)]
struct ImportedProperty {
    key: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Edit {
    /// Nothing takes the property away.
    Set(Json),
    /// Selects an option, a tag or a person, or takes it out.
    Choose(String),
    Draft(String),
}

/// A change of one property in the whole vault.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum DefinitionChange {
    Rename(String),
    Kind(String),
    HoldsMany(bool),
    HidesEmpty(bool),
    AddOption(String),
    RenameOption { option: String, name: String },
    ColorOption { option: String, color: String },
    RemoveOption(String),
}

struct Showing<'a> {
    note: &'a PropertyMap,
    source: NoteSource,
    authors: Authors,
    types: PropertyTypes,
    collation: Collation,
    time_zone: TimeZone,
}

fn base_name(base: BaseType) -> &'static str {
    match base {
        BaseType::Text => "text",
        BaseType::Number => "number",
        BaseType::Select => "select",
        BaseType::Tags => "tags",
        BaseType::Person => "person",
        BaseType::Date => "date",
        BaseType::Checkbox => "checkbox",
        BaseType::Url => "url",
        BaseType::Email => "email",
        BaseType::Phone => "phone",
    }
}

fn is_automatic(property: &ResolvedProperty, types: &PropertyTypes) -> bool {
    property.info(types).is_some_and(|info| info.read_only)
}

fn plain(text: &str) -> Choice {
    Choice {
        id: text.to_owned(),
        label: text.to_owned(),
        color: "gray".to_owned(),
    }
}

impl SharedProperty {
    fn resolve(self, schema: &VaultSchema) -> ResolvedProperty {
        match (schema.get(&self.key), PropertyType::parse(&self.kind)) {
            (Some(definition), _) => ResolvedProperty::Defined(definition.clone()),
            (None, _) if self.key == ResolvedProperty::Tags.key() => ResolvedProperty::Tags,
            (None, PropertyType::BuiltIn(BuiltInType::Tags)) => ResolvedProperty::List {
                name: title_case(&self.key),
                key: self.key,
            },
            (None, kind) => ResolvedProperty::Observed {
                name: title_case(&self.key),
                key: self.key,
                kind: match kind {
                    PropertyType::BuiltIn(kind) => kind,
                    PropertyType::Custom(_) => BuiltInType::Text,
                },
            },
        }
    }
}

impl Showing<'_> {
    /// Who a value stands for.
    fn author(&self, value: &str) -> String {
        match self.authors.resolve(value) {
            Actor::Person { person, .. } => person.label.clone(),
            Actor::Device {
                label: Some(label), ..
            } => label.to_owned(),
            Actor::Device { is_current, .. } if is_current => "This device".to_owned(),
            Actor::Device { .. } => "Another device".to_owned(),
            Actor::Unknown => value.to_owned(),
        }
    }

    fn date(&self, text: &str) -> Option<String> {
        if let Ok(time) = text.parse::<Timestamp>() {
            let time = time.to_zoned(self.time_zone.clone());
            return Some(time.strftime("%b %-d, %Y at %H:%M").to_string());
        }
        let day: jiff::civil::Date = text.parse().ok()?;
        Some(day.strftime("%b %-d, %Y").to_string())
    }

    fn show(&self, property: &ResolvedProperty) -> ShownProperty {
        let (key, kind) = (property.key(), property.kind());
        let (base, info) = (property.base(&self.types), property.info(&self.types));
        let definition = property.definition();
        let value = system_value(&kind, self.note.get(key), &self.source);
        let value = value.as_deref().filter(|value| !is_empty(value));
        let text = value.map_or_else(String::new, |value| value.to_text().into_owned());
        let is_author = matches!(
            kind,
            PropertyType::BuiltIn(BuiltInType::CreatedBy | BuiltInType::LastEditedBy)
        );
        let items = value_list(value).iter();
        let values: Vec<_> = match base {
            BaseType::Select => items.map(|item| option_of(property, item)).collect(),
            BaseType::Person => items
                .map(|item| Choice {
                    label: self.author(&item.to_text()),
                    ..plain(&item.to_text())
                })
                .collect(),
            BaseType::Tags => tag_list(value).iter().map(|tag| plain(tag)).collect(),
            _ => Vec::new(),
        };
        let labels = || {
            let labels: Vec<_> = values.iter().map(|value| &*value.label).collect();
            labels.join(", ")
        };
        let is_checked = value == Some(&Value::Bool(true));
        ShownProperty {
            key: key.to_owned(),
            name: property.name().to_owned(),
            kind: kind.name().to_owned(),
            kind_name: info
                .map_or(kind.name(), |info| info.display_name)
                .to_owned(),
            base: base_name(base),
            holds_many: definition.is_some_and(|definition| definition.holds_many(&self.types)),
            hides_empty: definition
                .is_some_and(|definition| definition.hide_when_empty == Some(true)),
            options: definition.map_or_else(Vec::new, |definition| {
                let options = definition.sorted_options(&self.collation).into_iter();
                options.map(choice).collect()
            }),
            is_on_note: self.note.contains_key(key),
            text: match base {
                _ if is_author => self.author(&text),
                BaseType::Select | BaseType::Person | BaseType::Tags => labels(),
                BaseType::Checkbox if value.is_some() => {
                    if is_checked { "Yes" } else { "No" }.to_owned()
                }
                BaseType::Date => self.date(&text).unwrap_or_else(|| text.clone()),
                _ => text.clone(),
            },
            link: property_link(base, &text),
            is_checked,
            day: (base == BaseType::Date)
                .then(|| text.parse::<jiff::civil::Date>().ok())
                .flatten()
                .map(|day| day.to_string()),
            draft: text,
            values,
        }
    }
}

impl DefinitionChange {
    /// Returns the id of a new option.
    fn apply(
        self,
        definition: &mut PropertyDefinition,
        types: &PropertyTypes,
        factory: &mut Factory<'_>,
    ) -> Result<Option<String>, CoreError> {
        let mut change_option = |id: &str, change: &dyn Fn(&mut properties::PropertyOption)| {
            let mut options = definition.options.iter_mut().flatten();
            let option = options.find(|option| option.id.as_str() == id);
            change(option.ok_or_else(|| refused("the option is gone"))?);
            Ok::<_, CoreError>(())
        };
        match self {
            Self::Rename(name) => definition.name = Label::parse(&name).map_err(failed)?,
            Self::Kind(kind) => definition.change_kind(PropertyType::parse(&kind), types),
            Self::HoldsMany(is_on) => definition.multiple = Some(is_on),
            Self::HidesEmpty(is_on) => definition.hide_when_empty = Some(is_on),
            Self::AddOption(name) => {
                let name = Label::parse(&name).map_err(failed)?;
                let id = definition.add_option(name, None, factory);
                return Ok(Some(id.to_string()));
            }
            Self::RenameOption { option, name } => {
                let name = Label::parse(&name).map_err(failed)?;
                change_option(&option, &|option| option.label = name.clone())?;
            }
            Self::ColorOption { option, color } => {
                let color = Color::parse(&color).map_err(failed)?;
                change_option(&option, &|option| option.color = color)?;
            }
            Self::RemoveOption(option) => {
                definition.remove_option(&OptionId::parse(&option).map_err(failed)?);
            }
        }
        Ok(None)
    }
}

#[uniffi::export]
impl OpenVault {
    /// The properties of a note whose text is `text`.
    pub fn note_properties(
        &self,
        note: &str,
        text: &str,
        context: &str,
    ) -> Result<String, CoreError> {
        let Context {
            shared,
            revealed,
            origin,
            reader,
        } = read(context)?;
        let source = self.source(note, origin)?;
        let (schema, types) = (self.schema()?, PropertyTypes::default());
        let note = PropertyMap::read(text).map_err(failed)?;
        let showing = Showing {
            note: &note,
            source,
            authors: reader.authors(),
            collation: reader.collation()?,
            time_zone: reader.time_zone(),
            types,
        };
        let is_revealed = |key: &str| revealed.iter().any(|revealed| revealed == key);

        let defined = schema.properties().iter().cloned();
        let mut known: Vec<_> = defined.map(ResolvedProperty::Defined).collect();
        known.extend(observe_properties(&note, &schema));
        let own = visible_properties(&known, &note, &showing.source, is_revealed);
        let shared = shared.into_iter();
        let mut shown: Vec<_> = shared.map(|property| property.resolve(&schema)).collect();
        shown.retain(|property| {
            let definition = property.definition();
            let hides_empty = definition.is_some_and(|it| it.hide_when_empty == Some(true));
            let has_value = note
                .get(property.key())
                .is_some_and(|value| !is_empty(value));
            !hides_empty || has_value || is_revealed(property.key())
        });
        let is_in = |list: &[ResolvedProperty], key: &str| {
            list.iter().any(|property| property.key() == key)
        };
        let own: Vec<_> = own
            .into_iter()
            .filter(|it| !is_in(&shown, it.key()))
            .collect();
        shown.extend(own);
        shown.retain(|property| !is_automatic(property, &showing.types));

        if !is_in(&known, ResolvedProperty::Tags.key()) {
            known.insert(0, ResolvedProperty::Tags);
        }
        known.retain(|it| !is_in(&shown, it.key()) && it.key() != DATABASE);
        let (automatic, others): (Vec<_>, Vec<_>) = known
            .iter()
            .partition(|property| is_automatic(property, &showing.types));
        json(&NoteProperties {
            shown: shown
                .iter()
                .map(|property| showing.show(property))
                .collect(),
            automatic: automatic.into_iter().map(|it| showing.show(it)).collect(),
            others: others.into_iter().map(|it| showing.show(it)).collect(),
        })
    }

    /// The properties that the rows around a note have in common. None outside of a database.
    pub fn shared_properties(&self, note: &str) -> Result<String, CoreError> {
        let (path, notes) = (parse(note)?, self.notes()?);
        let folder = path.parent().unwrap_or_else(VaultPath::root);
        let database = match is_row_path(path.as_str(), folder.as_str()) {
            true => self.database(&notes, &folder, &Reader::nobody())?,
            false => None,
        };
        let properties = database.as_ref().map_or(&[][..], Database::properties);
        let shared = properties.iter().map(|property| SharedProperty {
            key: property.key().to_owned(),
            kind: property.kind().name().to_owned(),
        });
        json(&shared.collect::<Vec<_>>())
    }

    /// The text of a note after a control changed a property.
    pub fn edit_property(&self, text: &str, key: &str, edit: &str) -> Result<String, CoreError> {
        let schema = self.schema()?;
        let property = match schema.get(key) {
            Some(definition) => ResolvedProperty::Defined(definition.clone()),
            None if key == ResolvedProperty::Tags.key() => ResolvedProperty::Tags,
            None => {
                let note = PropertyMap::read(text).map_err(failed)?;
                let mut known = observe_properties(&note, &schema);
                known.extend(observe_lists(&note, &schema));
                let observed = known.into_iter().find(|property| property.key() == key);
                observed.unwrap_or_else(|| ResolvedProperty::Observed {
                    key: key.to_owned(),
                    name: title_case(key),
                    kind: BuiltInType::Text,
                })
            }
        };
        let edit = match read(edit)? {
            Edit::Set(value) => ValueEdit::Set(from_json(&value)),
            Edit::Choose(item) => ValueEdit::Choose(item),
            Edit::Draft(text) => ValueEdit::Draft(text),
        };
        let patch = edit.patch(text, &property, &schema, &PropertyTypes::default());
        Ok(patch.map_err(failed)?.apply(text))
    }

    /// The text of a note with what the app itself writes in it. `author` edits on this phone.
    pub fn stamp_note(
        &self,
        text: &str,
        write: NoteWrite,
        author: Option<String>,
    ) -> Result<String, CoreError> {
        let stamps = NoteStamps {
            schema: self.schema()?.into(),
            author,
        };
        let event = match write {
            NoteWrite::Created => NoteEvent::Created,
            NoteWrite::Duplicated => NoteEvent::Duplicated,
            NoteWrite::Saved => NoteEvent::Saved,
        };
        let patch = stamps.patch(event, text, &Timestamp::now().into());
        Ok(patch.map_err(failed)?.apply(text))
    }

    /// Defines a property for the whole vault. Returns its key.
    pub fn define_property(&self, name: &str, kind: &str) -> Result<String, CoreError> {
        let new = NewProperty {
            name: Label::parse(name).map_err(failed)?,
            kind: PropertyType::parse(kind),
            key: None,
        };
        let define =
            |schema: &mut VaultSchema, types: &PropertyTypes, factory: &mut Factory<'_>| {
                schema.define(new.clone(), types, factory)
            };
        Ok(self.edit_schema(define)?.key.to_string())
    }

    /// Defines properties that notes from another app have, as `[{key, type}]`. What the vault
    /// knows already stays. Returns how many are new.
    pub fn import_properties(&self, properties: &str) -> Result<u32, CoreError> {
        let properties: Vec<ImportedProperty> = read(properties)?;
        let named = properties
            .iter()
            .filter_map(|ImportedProperty { key, kind }| {
                Some((Label::parse(key).ok()?, PropertyType::parse(kind)))
            });
        let named: Vec<_> = named.collect();
        if named.is_empty() {
            return Ok(0);
        }
        self.edit_schema(|schema, types, factory| {
            let mut added = 0;
            for (key, kind) in &named {
                let lower = key.as_str().to_lowercase();
                let is_known = schema.properties().iter().any(|known| {
                    known.key.as_str().to_lowercase() == lower
                        || known.name.as_str().to_lowercase() == lower
                });
                if is_known {
                    continue;
                }
                let new = NewProperty {
                    name: key.clone(),
                    kind: kind.clone(),
                    key: Some(key.clone()),
                };
                schema.define(new, types, factory)?;
                added += 1;
            }
            Ok(added)
        })
    }

    /// Changes a property in the whole vault. One that only notes have gets a definition, with the
    /// type `kind`. Returns the id of a new option.
    pub fn change_property(
        &self,
        key: &str,
        kind: &str,
        change: &str,
    ) -> Result<Option<String>, CoreError> {
        let (key, kind) = (
            Label::parse(key).map_err(failed)?,
            PropertyType::parse(kind),
        );
        self.edit_schema(|schema, types, factory| {
            let definition = match schema.get(key.as_str()) {
                Some(definition) => definition.clone(),
                None => {
                    let name = Label::parse(&title_case(key.as_str()));
                    let new = NewProperty {
                        name: name.unwrap_or_else(|_| key.clone()),
                        kind: kind.clone(),
                        key: Some(key.clone()),
                    };
                    schema.define(new, types, factory)?
                }
            };
            let change = read::<DefinitionChange>(change);
            schema.change(&definition.id, types, |definition| {
                change?.apply(definition, types, factory)
            })
        })?
    }
}

impl OpenVault {
    pub(crate) fn schema(&self) -> Result<VaultSchema, CoreError> {
        let path = StatePath::parse(StoredSchema::PATH).map_err(failed)?;
        let stored = self.vault.read_state::<StoredSchema>(&path)?;
        let schema = stored.unwrap_or_default().read(&PropertyTypes::default());
        schema.map_err(failed)
    }

    /// `edit` runs again when sync changed the file meanwhile.
    pub(crate) fn edit_schema<R>(
        &self,
        edit: impl Fn(&mut VaultSchema, &PropertyTypes, &mut Factory<'_>) -> Result<R, SchemaError>,
    ) -> Result<R, CoreError> {
        let path = StatePath::parse(StoredSchema::PATH).map_err(failed)?;
        let types = PropertyTypes::default();
        let edited = (self.vault).update_state(&path, |stored: &mut StoredSchema| {
            stored.edit(&types, &edit)
        })?;
        Ok(edited.map_err(failed)?.1)
    }

    /// What the vault and the server know about a note, for a text that does not say it.
    fn source(&self, path: &str, origin: Option<FileOrigin>) -> Result<NoteSource, CoreError> {
        let file = self.vault.stat(&parse(path)?)?;
        let made = file.stamp().and_then(|stamp| stamp.made());
        let made =
            made.and_then(|made| Timestamp::from_millisecond(milliseconds(made) as i64).ok());
        let local = NoteSource {
            created_at: made.map(|made| properties::Timestamp::from(made).to_string()),
            ..NoteSource::default()
        };
        Ok(origin.map_or(local.clone(), |origin| NoteSource {
            created_at: origin.created_at.or(local.created_at),
            created_by: origin.created_by,
            last_edited_at: origin.edited_at,
            last_edited_by: origin.edited_by.or_else(|| {
                let device = origin.device_id.as_deref();
                device.map(|device| format!("device:{device}"))
            }),
            ..NoteSource::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use serde_json::json as value;

    use super::*;

    fn parsed(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    fn open(folder: &std::path::Path) -> OpenVault {
        fs::write(folder.join("Note.md"), "").unwrap();
        OpenVault::new(folder.to_str().unwrap()).unwrap()
    }

    fn properties(vault: &OpenVault, text: &str, revealed: &[&str]) -> Json {
        let context = value!({"shared": [], "revealed": revealed, "origin": null, "reader": {
            "today": "2026-10-05", "timeZone": "America/Sao_Paulo", "locale": "pt-BR",
            "user": "ana", "device": "phone", "devices": [],
            "members": [{"id": "ana", "label": "Ana Lima"}, {"id": "rui", "label": "Rui Sá"}],
        }});
        let shown = vault.note_properties("Note.md", text, &context.to_string());
        parsed(&shown.unwrap())
    }

    fn rows(list: &Json) -> Vec<(&str, &str)> {
        let rows = list.as_array().unwrap().iter();
        rows.map(|row| (row["key"].as_str().unwrap(), row["text"].as_str().unwrap()))
            .collect()
    }

    #[test]
    fn an_edit_changes_one_line_of_the_note() {
        let folder = tempfile::tempdir().unwrap();
        let vault = open(folder.path());
        let status = vault.define_property("Status", "select").unwrap();
        vault.define_property("Team", "person").unwrap();
        vault.define_property("Pages", "number").unwrap();
        let change = |key: &str, change: Json| {
            vault
                .change_property(key, "text", &change.to_string())
                .unwrap()
        };
        let open = change(&status, value!({"addOption": "Open"})).unwrap();
        change("team", value!({"holdsMany": true}));
        let edit =
            |text: &str, key: &str, edit: Json| vault.edit_property(text, key, &edit.to_string());

        let text = "---\n# mine\nnote: 'a'   # kept\ntags: [Work]\n---\nBody\n".to_owned();
        let text = edit(&text, "status", value!({"choose": open})).unwrap();
        let text = edit(&text, "team", value!({"choose": "ana"})).unwrap();
        let text = edit(&text, "team", value!({"choose": "rui"})).unwrap();
        let text = edit(&text, "pages", value!({"draft": " 12 "})).unwrap();
        let text = edit(&text, "tags", value!({"choose": "work"})).unwrap();
        let text = edit(&text, "tags", value!({"choose": "home"})).unwrap();
        assert!(text.contains("# mine\nnote: 'a'   # kept\n"), "{text}");
        assert!(text.ends_with("---\nBody\n"), "{text}");
        let shown = properties(&vault, &text, &[]);
        let expected = [
            ("tags", "home"),
            ("status", "Open"),
            ("team", "Ana Lima, Rui Sá"),
            ("pages", "12"),
            ("note", "a"),
        ];
        assert_eq!(rows(&shown["shown"]), expected);

        let refused = edit(&text, "pages", value!({"draft": "many"}));
        assert!(refused.is_err());
        let text = edit(&text, "pages", value!({"draft": ""})).unwrap();
        assert!(!text.contains("pages"), "{text}");
        assert_eq!(
            rows(&properties(&vault, &text, &[])["others"]),
            [("pages", "")]
        );
        let revealed = properties(&vault, &text, &["pages"]);
        assert!(rows(&revealed["shown"]).contains(&("pages", "")));
    }

    #[test]
    fn a_list_without_a_definition_goes_only_when_a_person_removes_it() {
        let folder = tempfile::tempdir().unwrap();
        let vault = open(folder.path());
        let edit = |text: &str, edit: Json| {
            let edited = vault.edit_property(text, "aliases", &edit.to_string());
            edited.unwrap()
        };
        let text = "---\naliases:\n  - Trip\nnote: a\n---\nBody\n";
        let emptied = edit(text, value!({"choose": "Trip"}));
        assert_eq!(emptied, "---\naliases: []\nnote: a\n---\nBody\n");
        let removed = "---\nnote: a\n---\nBody\n";
        assert_eq!(edit(text, value!({"set": null})), removed);
        assert_eq!(edit(&emptied, value!({"set": null})), removed);
    }

    #[test]
    fn a_change_of_a_property_keeps_what_the_file_of_the_vault_has() {
        let folder = tempfile::tempdir().unwrap();
        let stored = folder.path().join(".pitaya/schema/properties.json");
        fs::create_dir_all(stored.parent().unwrap()).unwrap();
        fs::write(
            &stored,
            r#"{"version": 1, "properties": [], "later": true}"#,
        )
        .unwrap();
        let vault = open(folder.path());
        let change = |change: Json| vault.change_property("due_day", "date", &change.to_string());
        change(value!({"rename": "Due"})).unwrap();
        let file = parsed(&fs::read_to_string(&stored).unwrap());
        assert_eq!(file["later"], true);
        assert_eq!(file["properties"][0]["key"], "due_day");
        assert_eq!(file["properties"][0]["name"], "Due");
        assert_eq!(file["properties"][0]["type"], "date");
        assert!(change(value!({"rename": " "})).is_err());
        assert_eq!(parsed(&fs::read_to_string(&stored).unwrap()), file);
        assert_eq!(vault.define_property("due", "text").unwrap(), "due-2");
        let imported = r#"[{"key": "Due", "type": "text"}, {"key": "aliases-2", "type": "tags"}]"#;
        assert_eq!(vault.import_properties(imported).unwrap(), 1);
        let file = parsed(&fs::read_to_string(&stored).unwrap());
        assert_eq!(file["properties"][2]["key"], "aliases-2");
        assert_eq!(vault.import_properties(imported).unwrap(), 0);
    }

    #[test]
    fn the_app_stamps_only_what_the_note_has() {
        let folder = tempfile::tempdir().unwrap();
        let vault = open(folder.path());
        let author = || Some("ana".to_owned());
        let stamp = |text: &str, write| vault.stamp_note(text, write, author()).unwrap();
        assert_eq!(stamp("Text\n", NoteWrite::Created), "Text\n");
        vault.define_property("Created", "created_time").unwrap();
        vault.define_property("Editor", "last_edited_by").unwrap();
        assert!(stamp("Text\n", NoteWrite::Created).starts_with("---\ncreated: "));
        assert_eq!(stamp("Text\n", NoteWrite::Saved), "Text\n");
        let stamped = stamp("---\neditor: rui\n---\nText\n", NoteWrite::Saved);
        assert_eq!(stamped, "---\neditor: ana\n---\nText\n");
        let shown = properties(&vault, &stamped, &[]);
        assert!(shown["shown"].as_array().unwrap().is_empty());
        assert_eq!(rows(&shown["automatic"])[1], ("editor", "Ana Lima"));
    }
}
