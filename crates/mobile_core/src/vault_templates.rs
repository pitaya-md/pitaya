use indexmap::IndexMap;
use jiff::{Timestamp, Zoned, tz::TimeZone};
use markdown::{Frontmatter, Value};
use properties::PropertyMap;
use serde::{Deserialize, Serialize};
use templates::{
    Bundle, Context, DailyNotes, GroupKind, Library, NewTemplate, NotePreview, NoteRequest, Origin,
    Remote, Segment, Share, ShareKey, SharedTemplate, Template, TemplateChanges, group_templates,
    render, split_segments, value_groups, value_label,
};
use vault::VaultPath;

use crate::{
    CoreError, OpenVault,
    error::{failed, json, read, refused},
};

/// The title in the example of the settings of a template, and in the list an empty one.
const NO_TITLE: &str = "";

/// A template of the vault, or one that only the server and the memory of the app have.
#[derive(Serialize, Deserialize)]
struct Source {
    template: Template,
    /// `None` for one of the vault, whose text is in its own file.
    #[serde(default)]
    body: Option<String>,
}

#[derive(Serialize)]
struct TemplateList {
    /// Those of the vault, then those of the team.
    templates: Vec<ListedTemplate>,
    /// The ids of the last ones that were used.
    recent: Vec<String>,
    /// What this vault shared, by what it is.
    shares: IndexMap<String, Share>,
}

#[derive(Serialize)]
struct ListedTemplate {
    #[serde(flatten)]
    template: Template,
    place: Place,
}

/// Where a template puts a note, in words.
#[derive(Serialize)]
struct Place {
    folder: String,
    /// Without `.md`.
    file: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Draft {
    name: String,
    body: String,
    file_name_pattern: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            name: String::new(),
            body: String::new(),
            file_name_pattern: "{{ note.title }}".to_owned(),
        }
    }
}

#[derive(Deserialize)]
struct Request {
    title: String,
    folder: Option<String>,
}

#[derive(Serialize)]
struct Preview {
    folder: String,
    /// Without `.md`.
    file: String,
    #[serde(flatten)]
    page: Page,
}

#[derive(Serialize)]
struct Page {
    properties: Vec<PageProperty>,
    body: String,
}

#[derive(Serialize)]
struct PageProperty {
    key: String,
    value: String,
    /// Whether a value of the template gives it.
    placeholder: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailySettings {
    folder: String,
    format: String,
    template_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Daily {
    path: String,
    is_new: bool,
}

#[derive(Serialize)]
struct Example {
    expression: String,
    example: String,
}

impl Request {
    fn note(self) -> NoteRequest {
        NoteRequest {
            title: Some(self.title),
            folder: self.folder,
            file_name: None,
        }
    }
}

impl DailySettings {
    fn notes(self) -> DailyNotes {
        DailyNotes {
            folder: self.folder,
            format: self.format,
            template_id: self.template_id,
        }
    }
}

/// The phone names its time zone, because its own list of them is not where others have it.
fn now(time_zone: &str) -> Zoned {
    let zone = TimeZone::get(time_zone).unwrap_or_else(|_| TimeZone::system());
    Timestamp::now().to_zoned(zone)
}

fn without_extension(name: &str) -> String {
    let stem = name.len().saturating_sub(".md".len());
    match name.get(stem..) {
        Some(extension) if extension.eq_ignore_ascii_case(".md") => name[..stem].to_owned(),
        _ => name.to_owned(),
    }
}

fn written(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(value) => value.to_string(),
        Value::Integer(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::List(values) => values.iter().map(written).collect::<Vec<_>>().join(", "),
        Value::Map(_) => String::new(),
    }
}

/// The source of a template and the note that it gives have the same properties.
fn page(content: &str, source: &str) -> Page {
    let start = Frontmatter::read(content).map_or(0, |found| found.range().end);
    let source = PropertyMap::read(source).unwrap_or_default();
    let properties = PropertyMap::read(content).unwrap_or_default();
    let shown = properties.iter().map(|(key, value)| PageProperty {
        key: key.to_owned(),
        value: written(value),
        placeholder: source
            .get(key)
            .is_some_and(|value| written(value).contains("{{")),
    });
    Page {
        properties: shown.collect(),
        body: content[start..].to_owned(),
    }
}

/// The values of a template as the words that the app has for them.
fn in_words(text: &str, mark: &str) -> String {
    let segments = split_segments(text).into_iter();
    let words = segments.map(|segment| match segment {
        Segment::Text(text) => text.to_owned(),
        Segment::Value(expression) => format!("{mark}{}{mark}", value_label(&expression)),
    });
    words.collect()
}

#[uniffi::export]
impl OpenVault {
    /// The templates of the vault and `team`, those that the team shares.
    pub fn templates(&self, team: &str, time_zone: &str) -> Result<String, CoreError> {
        let library = Library::new(self.vault.clone());
        let mut templates = library.templates().map_err(failed)?;
        templates.extend(read::<Vec<Template>>(team)?);
        let now = now(time_zone);
        let recent = group_templates(&templates, "", true, true).into_iter();
        let recent = recent.filter(|group| group.kind == GroupKind::Recent);
        let recent = recent.flat_map(|group| group.templates);
        let recent = recent.map(|template| template.id.clone()).collect();
        let listed = templates.into_iter().map(|template| ListedTemplate {
            place: self.place(&template, NO_TITLE, &now),
            template,
        });
        json(&TemplateList {
            templates: listed.collect(),
            recent,
            shares: library.shares().map_err(failed)?,
        })
    }

    /// Returns the template.
    pub fn create_template(&self, draft: &str) -> Result<String, CoreError> {
        let draft: Draft = read(draft)?;
        let new = NewTemplate {
            name: draft.name,
            body: draft.body,
            file_name_pattern: Some(draft.file_name_pattern),
            ask_name: Some(true),
            ..NewTemplate::default()
        };
        let library = Library::new(self.vault.clone());
        json(&library.create(new, &now("UTC")).map_err(failed)?)
    }

    /// Changes where the notes of a template go and what they are called.
    pub fn place_template(&self, id: &str, folder: &str, file: &str) -> Result<(), CoreError> {
        let changes = TemplateChanges {
            target_folder_pattern: Some(folder.trim().to_owned()),
            file_name_pattern: Some(file.trim().to_owned()),
            ..TemplateChanges::default()
        };
        let library = Library::new(self.vault.clone());
        let changed = library.update(id, &changes, &now("UTC"));
        changed.map(drop).map_err(failed)
    }

    pub fn delete_template(&self, id: &str) -> Result<(), CoreError> {
        let library = Library::new(self.vault.clone());
        library.delete(id).map(drop).map_err(failed)
    }

    /// Makes one that everyone can use a template of the vault. Returns it.
    pub fn add_public_template(
        &self,
        bundle: &str,
        slug: String,
        version: u32,
    ) -> Result<String, CoreError> {
        let Bundle::Note(new) = Bundle::parse_public(bundle.as_bytes()).map_err(failed)? else {
            return Err(refused("This isn’t a note template."));
        };
        let remote = Remote {
            id: slug,
            version: version.into(),
            shared_by: None,
            group: None,
        };
        let library = Library::new(self.vault.clone());
        let added = library.create_public(new, Origin::Market, remote, &now("UTC"));
        json(&added.map_err(failed)?)
    }

    /// Where a template with these patterns would put a note.
    pub fn template_place(
        &self,
        template: &str,
        title: &str,
        time_zone: &str,
    ) -> Result<String, CoreError> {
        json(&self.place(&read(template)?, title, &now(time_zone)))
    }

    /// The note that a template would make now, without making it.
    pub fn preview_template(
        &self,
        source: &str,
        request: &str,
        time_zone: &str,
    ) -> Result<String, CoreError> {
        let library = Library::new(self.vault.clone());
        let (template, body) = sourced(&library, source)?;
        let request = read::<Request>(request)?.note();
        let note = library.preview_body(&template, &body, &request, &now(time_zone));
        let NotePreview { path, content } = note.map_err(failed)?;
        json(&Preview {
            folder: path.parent().unwrap_or_else(VaultPath::root).to_string(),
            file: without_extension(path.name()),
            page: page(&content, &body),
        })
    }

    /// Returns the path of the note.
    pub fn note_from_template(
        &self,
        source: &str,
        request: &str,
        time_zone: &str,
    ) -> Result<String, CoreError> {
        let library = Library::new(self.vault.clone());
        let (template, body) = sourced(&library, source)?;
        let request = read::<Request>(request)?.note();
        let (schema, now) = (self.schema()?, now(time_zone));
        let path = library.create_note_with(&template, &body, &request, &schema, &now);
        Ok(path.map_err(failed)?.to_string())
    }

    /// The text of a note with a template at `offset`, in UTF-16 units of its body. Without one it
    /// goes to the end. Properties that the note has stay.
    pub fn insert_template(
        &self,
        source: &str,
        text: &str,
        title: &str,
        offset: Option<u32>,
        time_zone: &str,
    ) -> Result<String, CoreError> {
        let library = Library::new(self.vault.clone());
        let (template, body) = sourced(&library, source)?;
        let inserted = library.insertion_with(&template, &body, title, &now(time_zone));
        let start = Frontmatter::read(text).map_or(0, |found| found.range().end);
        let mut left = offset.map_or(usize::MAX, |offset| offset as usize);
        let before = text[start..].chars().take_while(|letter| {
            let fits = letter.len_utf16() <= left;
            left = left.saturating_sub(letter.len_utf16());
            fits
        });
        let at = start + before.map(char::len_utf8).sum::<usize>();
        let patch = inserted.and_then(|inserted| inserted.patch(text, at));
        Ok(patch.map_err(failed)?.apply(text))
    }

    /// The path of the note of today, whether it exists or not.
    pub fn daily_note_path(&self, settings: &str, time_zone: &str) -> Result<String, CoreError> {
        let settings = read::<DailySettings>(settings)?.notes();
        Ok(settings.path(&now(time_zone)).map_err(failed)?.to_string())
    }

    /// Finds the note of today or makes it.
    pub fn open_daily_note(&self, settings: &str, time_zone: &str) -> Result<String, CoreError> {
        let settings = read::<DailySettings>(settings)?.notes();
        let library = Library::new(self.vault.clone());
        let note = library.daily_note(&settings, &self.schema()?, &now(time_zone));
        let note = note.map_err(failed)?;
        json(&Daily {
            path: note.path.to_string(),
            is_new: note.is_new,
        })
    }

    /// Keeps where the server has the database of a folder as a template.
    pub fn remember_shared_database(&self, folder: &str, share: &str) -> Result<(), CoreError> {
        let key = ShareKey::Database(VaultPath::parse(folder)?);
        let library = Library::new(self.vault.clone());
        let remembered = library.remember_share(&key, &read(share)?);
        remembered.map_err(failed)
    }

    /// What the values of a template give now.
    pub fn template_examples(
        &self,
        template: &str,
        title: &str,
        time_zone: &str,
    ) -> Result<String, CoreError> {
        let now = now(time_zone);
        let groups = self.with_context(&read(template)?, title, &now, value_groups);
        let options = groups.into_iter().flat_map(|group| group.options);
        let examples = options.map(|option| Example {
            expression: option.expression,
            example: option.example,
        });
        json(&examples.collect::<Vec<_>>())
    }
}

impl OpenVault {
    fn with_context<R>(
        &self,
        template: &Template,
        title: &str,
        now: &Zoned,
        ask: impl FnOnce(&Context<'_>) -> R,
    ) -> R {
        let location = self.vault.location();
        ask(&Context {
            now,
            vault_name: &location.file_name().unwrap_or_default().to_string_lossy(),
            vault_path: &location.to_string_lossy(),
            template_name: &template.name,
            note_title: title,
            note_file_name: "",
            note_folder: "",
            custom: template.custom_placeholders.as_ref(),
        })
    }

    /// A pattern that cannot be read stays as it is, because a person may be writing it.
    fn place(&self, template: &Template, title: &str, now: &Zoned) -> Place {
        self.with_context(template, title, now, |context| {
            let shown = |pattern: &str| match render(pattern, context) {
                Ok(text) => text.trim().to_owned(),
                Err(_) => pattern.to_owned(),
            };
            Place {
                folder: shown(&template.target_folder_pattern),
                file: without_extension(&shown(&template.file_name_pattern)),
            }
        })
    }
}

fn sourced(library: &Library, source: &str) -> Result<(Template, String), CoreError> {
    let Source { template, body } = read(source)?;
    let body = match body {
        Some(body) => body,
        None => library.body(&template).map_err(failed)?,
    };
    Ok((template, body))
}

/// A note template of the team, from what the server gives. `None` when it is of a database.
#[uniffi::export]
pub fn read_team_template(
    bundle: &str,
    remote: &str,
    updated_at: &str,
) -> Result<Option<String>, CoreError> {
    let Bundle::Note(new) = Bundle::parse(bundle.as_bytes()).map_err(failed)? else {
        return Ok(None);
    };
    let shared = SharedTemplate::new(read(remote)?, updated_at, new);
    let source = Source {
        template: shared.template().clone(),
        body: Some(shared.body().to_owned()),
    };
    json(&source).map(Some)
}

/// The preset of a shared database, as text. `None` when it is a note template.
#[uniffi::export]
pub fn read_shared_preset(bundle: &str) -> Result<Option<String>, CoreError> {
    match Bundle::parse(bundle.as_bytes()).map_err(failed)? {
        Bundle::Note(_) => Ok(None),
        Bundle::Database(preset) => Ok(Some(preset.to_json().map_err(failed)?)),
    }
}

/// What a database goes to the server as.
#[uniffi::export]
pub fn share_preset(preset: &str) -> Result<String, CoreError> {
    let preset = properties::database::Preset::parse(preset).map_err(failed)?;
    let bundle = Bundle::Database(preset).to_json().map_err(failed)?;
    String::from_utf8(bundle).map_err(failed)
}

/// The text of a template with its values in words.
#[uniffi::export]
pub fn template_page(text: &str) -> Result<String, CoreError> {
    let Page { properties, body } = page(text, text);
    let properties = properties.into_iter().map(|property| PageProperty {
        value: in_words(&property.value, ""),
        ..property
    });
    json(&Page {
        properties: properties.collect(),
        body: in_words(&body, "`"),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use serde_json::{Value as Json, json as value};

    use super::*;

    fn parsed(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_template_makes_notes_and_goes_into_others() {
        let folder = tempfile::tempdir().unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        vault.define_property("Created", "created_time").unwrap();
        let body = "---\nday: '{{ date.today }}'\nstatus: open\n---\n# {{ note.title }}\n";
        let draft = value!({"name": "Meeting", "body": body}).to_string();
        let template = parsed(&vault.create_template(&draft).unwrap());
        let id = template["id"].as_str().unwrap();
        vault
            .place_template(id, "Meetings ", "{{ note.title }}")
            .unwrap();
        let listed = parsed(&vault.templates("[]", "UTC").unwrap());
        assert_eq!(listed["templates"][0]["place"]["folder"], "Meetings");
        assert_eq!(listed["recent"], value!([]));

        let source = value!({"template": listed["templates"][0]}).to_string();
        let request = value!({"title": "Plan", "folder": null}).to_string();
        let preview = parsed(&vault.preview_template(&source, &request, "UTC").unwrap());
        assert_eq!(
            (&preview["folder"], &preview["file"]),
            (&value!("Meetings"), &value!("Plan"))
        );
        assert_eq!(preview["properties"][0]["placeholder"], true);
        assert_eq!(
            preview["properties"][1],
            value!({"key": "status", "value": "open", "placeholder": false})
        );

        let made = vault.note_from_template(&source, &request, "UTC").unwrap();
        assert_eq!(made, "Meetings/Plan.md");
        let again = vault.note_from_template(&source, &request, "UTC").unwrap();
        assert_ne!(again, made);
        let text = fs::read_to_string(folder.path().join(&made)).unwrap();
        assert!(
            text.contains("created: ") && text.ends_with("# Plan\n"),
            "{text}"
        );
        let listed = parsed(&vault.templates("[]", "UTC").unwrap());
        assert_eq!(listed["recent"], value!([id]));

        let note = "---\nstatus: done\n---\né😀 one\ntwo\n";
        let insert = |offset| {
            vault
                .insert_template(&source, note, "Plan", offset, "UTC")
                .unwrap()
        };
        let inserted = insert(Some(8));
        assert!(
            inserted.contains("status: done") && inserted.contains("day: "),
            "{inserted}"
        );
        assert!(inserted.ends_with("é😀 one\n# Plan\ntwo\n"), "{inserted}");
        assert!(insert(None).ends_with("two\n# Plan\n"));
    }

    #[test]
    fn a_daily_note_is_made_once() {
        let folder = tempfile::tempdir().unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let settings = value!({"folder": "Daily", "format": "yyyy", "templateId": "gone"});
        let open = || parsed(&vault.open_daily_note(&settings.to_string(), "UTC").unwrap());
        let (first, second) = (open(), open());
        assert_eq!(
            (&first["isNew"], &second["isNew"]),
            (&value!(true), &value!(false))
        );
        assert_eq!(first["path"], second["path"]);
        let path = vault.daily_note_path(&settings.to_string(), "UTC").unwrap();
        assert_eq!(first["path"], path);
    }
}
