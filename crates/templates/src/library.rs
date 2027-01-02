use language::tr;
use std::sync::Arc;

use indexmap::IndexMap;
use jiff::Zoned;
use markdown::{
    Document, Patch, PatchError, PropertyChange, Replacement, Value, patch_frontmatter,
};
use properties::{NoteEvent, PropertyMap, VaultSchema, missing_property_changes, system_changes};
use uuid::Uuid;
use vault::{FileName, NameError, PathError, StatePath, StatePathError, Vault, VaultPath};

use crate::{
    Bundle, Origin, Remote, SharedTemplate, Template,
    definition::Manifest,
    render::{Context, RenderError, iso_time, render, render_text, slug},
};

const FOLDER: &str = ".pitaya/templates";
const MANIFEST: &str = "templates/manifest.json";
pub(crate) const DEFAULT_FILE_NAME: &str = "{{ note.title | slug }}";

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error(transparent)]
    Properties(#[from] PatchError),
    #[error(transparent)]
    Document(#[from] markdown::Error),
    #[error("{0}")]
    Path(#[from] PathError),
    #[error("{0}")]
    Name(#[from] NameError),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{}", tr!("there is no template \"{name}\"", name = .0))]
    Missing(String),
    #[error("{}", tr!("a template needs a name"))]
    NoName,
    #[error("{}", tr!("a new note needs a title"))]
    NoTitle,
    #[error("{}", tr!("a new note goes to a folder of the vault that is not the one of the app"))]
    OutsideVault,
}

/// The templates of a vault. Nothing of the vault is kept in memory, so every call sees what is on
/// disk. What the team shares is only in memory.
#[derive(Clone)]
pub struct Library {
    vault: Vault,
    team: Arc<[SharedTemplate]>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewTemplate {
    pub name: String,
    pub description: String,
    pub body: String,
    pub target_folder_pattern: String,
    /// Without one, the title of the note in small letters and `-`.
    pub file_name_pattern: Option<String>,
    pub custom_placeholders: Option<IndexMap<String, String>>,
    pub ask_name: Option<bool>,
}

/// What to change in a template. The rest stays.
#[derive(Clone, Debug, Default)]
pub struct TemplateChanges {
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
    pub target_folder_pattern: Option<String>,
    pub file_name_pattern: Option<String>,
    pub custom_placeholders: Option<IndexMap<String, String>>,
    pub ask_name: Option<bool>,
}

/// A note to make from a template. What is missing comes from the template.
#[derive(Clone, Debug, Default)]
pub struct NoteRequest {
    pub title: Option<String>,
    pub folder: Option<String>,
    pub file_name: Option<String>,
}

/// The note that a template would make now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePreview {
    pub path: VaultPath,
    pub content: String,
}

/// The text and the properties that a template adds to a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Insertion {
    pub properties: PropertyMap,
    pub body: String,
}

impl Library {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            team: Arc::default(),
        }
    }

    /// Adds what the team shares. It can be used like the templates of the vault, but not changed.
    pub fn with_team(mut self, team: Arc<[SharedTemplate]>) -> Self {
        self.team = team;
        self
    }

    /// The templates of the vault, then those of the team.
    pub fn all_templates(&self) -> Result<Vec<Template>, TemplateError> {
        let mut templates = self.templates()?;
        templates.extend(self.team.iter().map(|shared| shared.template().clone()));
        Ok(templates)
    }

    fn shared(&self, id: &str) -> Option<&SharedTemplate> {
        self.team.iter().find(|shared| shared.template().id == id)
    }

    /// The templates in the order of the file. A file that is not a valid list is an error and
    /// stays as it is.
    pub fn templates(&self) -> Result<Vec<Template>, TemplateError> {
        let manifest: Option<Manifest> = self.vault.read_state(&StatePath::parse(MANIFEST)?)?;
        Ok(manifest.unwrap_or_default().templates)
    }

    pub fn template(&self, id: &str) -> Result<Template, TemplateError> {
        let mut templates = self.templates()?.into_iter();
        let found = templates.find(|template| template.id == id);
        found.ok_or_else(|| TemplateError::Missing(id.to_owned()))
    }

    fn update_templates<R>(
        &self,
        change: impl Fn(&mut Vec<Template>) -> R,
    ) -> Result<R, TemplateError> {
        let path = StatePath::parse(MANIFEST)?;
        let changed = self.vault.update_state(&path, |manifest: &mut Manifest| {
            change(&mut manifest.templates)
        });
        Ok(changed?)
    }

    fn change_template(
        &self,
        id: &str,
        change: impl Fn(&mut Template),
    ) -> Result<Template, TemplateError> {
        let changed = self.update_templates(|templates| {
            let template = templates.iter_mut().find(|template| template.id == id)?;
            change(template);
            Some(template.clone())
        })?;
        changed.ok_or_else(|| TemplateError::Missing(id.to_owned()))
    }

    fn body_path(&self, template: &Template) -> Result<VaultPath, TemplateError> {
        Ok(VaultPath::parse(FOLDER)?.resolve(&template.body_path)?)
    }

    /// The text of a template with its values. Empty when the file is gone.
    pub fn body(&self, template: &Template) -> Result<String, TemplateError> {
        if template.source == Some(Origin::Team) {
            let shared = self.shared(&template.id);
            let shared = shared.ok_or_else(|| TemplateError::Missing(template.name.clone()))?;
            return Ok(shared.body().to_owned());
        }
        match self.vault.read(&self.body_path(template)?) {
            Ok(note) => Ok(note.text.to_string()),
            Err(vault::Error::NotFound(_)) => Ok(String::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// A template as other people get it. Fails when its text is gone, so that nobody gets an empty
    /// template in its place.
    pub fn bundle(&self, id: &str) -> Result<Bundle, TemplateError> {
        let template = self.template(id)?;
        let body = self.vault.read(&self.body_path(&template)?)?;
        Ok(Bundle::Note(NewTemplate {
            name: template.name,
            description: template.description.unwrap_or_default(),
            body: body.text.to_string(),
            target_folder_pattern: template.target_folder_pattern,
            file_name_pattern: Some(template.file_name_pattern),
            custom_placeholders: template.custom_placeholders,
            ask_name: template.ask_name,
        }))
    }

    fn write_body(&self, template: &Template, body: &str) -> Result<(), TemplateError> {
        let path = self.body_path(template)?;
        match self.vault.read_bytes(&path) {
            Ok(current) => self.vault.edit(&path, current.revision, body)?,
            Err(vault::Error::NotFound(_)) => self.vault.create(&path, body)?,
            Err(error) => return Err(error.into()),
        };
        Ok(())
    }

    pub fn create(&self, new: NewTemplate, now: &Zoned) -> Result<Template, TemplateError> {
        let body = new.body.clone();
        let template = Self::prepare(new, now)?;
        self.restore(&template, &body)?;
        Ok(template)
    }

    fn prepare(new: NewTemplate, now: &Zoned) -> Result<Template, TemplateError> {
        let id = Uuid::new_v4().to_string();
        let time = iso_time(now);
        Ok(Template {
            body_path: format!("{id}.md"),
            id,
            name: checked_name(&new.name)?,
            description: description(&new.description),
            target_folder_pattern: new.target_folder_pattern,
            file_name_pattern: new
                .file_name_pattern
                .unwrap_or_else(|| DEFAULT_FILE_NAME.to_owned()),
            custom_placeholders: new.custom_placeholders,
            ask_name: new.ask_name,
            source: Some(Origin::Vault),
            remote: None,
            last_used_at: None,
            created_at: time.clone(),
            updated_at: time,
        })
    }

    /// Adds a template that everyone can use. It becomes one of the vault, and remembers from where
    /// it came.
    pub fn create_public(
        &self,
        new: NewTemplate,
        origin: Origin,
        remote: Remote,
        now: &Zoned,
    ) -> Result<Template, TemplateError> {
        let body = new.body.clone();
        let template = Template {
            source: Some(origin),
            remote: Some(remote),
            ..Self::prepare(new, now)?
        };
        self.restore(&template, &body)?;
        Ok(template)
    }

    /// The newest copy that the vault has of a template that everyone can use.
    pub fn copy_of_public(&self, id: &str) -> Result<Option<Template>, TemplateError> {
        let version = |template: &Template| {
            let is_public = matches!(template.source, Some(Origin::Market | Origin::Link));
            let remote = template.remote.as_ref().filter(|_| is_public)?;
            (remote.id == id).then(|| remote.version.as_u64())
        };
        let copies = self.templates()?.into_iter();
        let copies = copies.filter_map(|template| Some((version(&template)?, template)));
        let newest = copies.max_by_key(|(version, _)| *version);
        Ok(newest.map(|(_, template)| template))
    }

    /// Puts back a template that was deleted, or one from another place.
    pub fn restore(&self, template: &Template, body: &str) -> Result<(), TemplateError> {
        self.write_body(template, body)?;
        self.update_templates(|templates| {
            templates.retain(|other| other.id != template.id);
            templates.push(template.clone());
        })
    }

    pub fn update(
        &self,
        id: &str,
        changes: &TemplateChanges,
        now: &Zoned,
    ) -> Result<Template, TemplateError> {
        let name = changes.name.as_deref().map(checked_name).transpose()?;
        if let Some(body) = &changes.body {
            self.write_body(&self.template(id)?, body)?;
        }
        self.change_template(id, |template| {
            if let Some(name) = &name {
                template.name.clone_from(name);
            }
            if let Some(text) = &changes.description {
                template.description = description(text);
            }
            if let Some(pattern) = &changes.target_folder_pattern {
                template.target_folder_pattern.clone_from(pattern);
            }
            if let Some(pattern) = &changes.file_name_pattern {
                template.file_name_pattern.clone_from(pattern);
            }
            if let Some(values) = &changes.custom_placeholders {
                template.custom_placeholders = Some(values.clone());
            }
            template.ask_name = changes.ask_name.or(template.ask_name);
            template.updated_at = iso_time(now);
        })
    }

    /// Copies a template of the vault or of the team into the vault.
    pub fn duplicate(&self, id: &str, now: &Zoned) -> Result<Template, TemplateError> {
        let template = match self.shared(id) {
            Some(shared) => shared.template().clone(),
            None => self.template(id)?,
        };
        let copy = NewTemplate {
            body: self.body(&template)?,
            name: format!("{} copy", template.name),
            description: template.description.unwrap_or_default(),
            target_folder_pattern: template.target_folder_pattern,
            file_name_pattern: Some(template.file_name_pattern),
            custom_placeholders: template.custom_placeholders,
            ask_name: template.ask_name,
        };
        self.create(copy, now)
    }

    /// Returns the template and its text, for [`restore`](Self::restore).
    pub fn delete(&self, id: &str) -> Result<(Template, String), TemplateError> {
        let template = self.template(id)?;
        let body = self.body(&template)?;
        self.update_templates(|templates| templates.retain(|template| template.id != id))?;
        match self.vault.delete(&self.body_path(&template)?) {
            Err(error) if !matches!(error, vault::Error::NotFound(_)) => Err(error.into()),
            _ => Ok((template, body)),
        }
    }

    /// Makes a template with the headings and the empty properties of a note.
    pub fn create_from_note(
        &self,
        name: &str,
        source: &str,
        target_folder_pattern: &str,
        now: &Zoned,
    ) -> Result<Template, TemplateError> {
        let new = NewTemplate {
            name: name.to_owned(),
            body: outline_of(source)?,
            target_folder_pattern: target_folder_pattern.to_owned(),
            file_name_pattern: Some("{{ note.title }}".to_owned()),
            ask_name: Some(true),
            ..NewTemplate::default()
        };
        self.create(new, now)
    }

    /// Remembers when a template was used, for the recent ones.
    pub fn mark_used(&self, id: &str, now: &Zoned) -> Result<(), TemplateError> {
        self.change_template(id, |template| template.last_used_at = Some(iso_time(now)))?;
        Ok(())
    }

    /// The note that a template would make, without making it.
    pub fn preview(
        &self,
        template: &Template,
        request: &NoteRequest,
        now: &Zoned,
    ) -> Result<NotePreview, TemplateError> {
        self.preview_body(template, &self.body(template)?, request, now)
    }

    /// Like [`preview`](Self::preview), for a text that is not saved yet.
    pub fn preview_body(
        &self,
        template: &Template,
        body: &str,
        request: &NoteRequest,
        now: &Zoned,
    ) -> Result<NotePreview, TemplateError> {
        let title = request.title.as_deref().map(str::trim);
        let title = title
            .filter(|title| !title.is_empty())
            .unwrap_or(&template.name);
        let location = self.vault.location();
        let vault_path = location.to_string_lossy();
        let vault_name = location.file_name().unwrap_or_default().to_string_lossy();
        let context = Context {
            now,
            vault_name: &vault_name,
            vault_path: &vault_path,
            template_name: &template.name,
            note_title: title,
            note_file_name: "",
            note_folder: "",
            custom: template.custom_placeholders.as_ref(),
        };
        let folder = match &request.folder {
            Some(folder) => folder.clone(),
            None => render(&template.target_folder_pattern, &context)?,
        };
        let folder = note_folder(&folder)?;
        let context = Context {
            note_folder: folder.as_str(),
            ..context
        };
        let file_name = match &request.file_name {
            Some(name) => name.clone(),
            None => render(&template.file_name_pattern, &context)?,
        };
        let file_name = note_file_name(&file_name, title)?;
        let context = Context {
            note_file_name: file_name.as_str(),
            ..context
        };
        // Braces that stay in a property can make all properties unreadable.
        let (properties, text) = body.split_at(body.len() - body_of(body).len());
        let content = render(properties, &context)? + &render_text(text, &context)?;
        Ok(NotePreview {
            content,
            path: folder.join(&file_name),
        })
    }

    /// Makes a note from a template, with a number in its name when that is taken.
    pub fn create_note(
        &self,
        template: &Template,
        request: &NoteRequest,
        schema: &VaultSchema,
        now: &Zoned,
    ) -> Result<VaultPath, TemplateError> {
        self.create_note_with(template, &self.body(template)?, request, schema, now)
    }

    /// Like [`create_note`](Self::create_note), for a template whose text the caller has.
    pub fn create_note_with(
        &self,
        template: &Template,
        body: &str,
        request: &NoteRequest,
        schema: &VaultSchema,
        now: &Zoned,
    ) -> Result<VaultPath, TemplateError> {
        let NotePreview { path, content } = self.preview_body(template, body, request, now)?;
        let content = with_creation_time(&content, schema, now)?;
        let path = self.vault.snapshot().available_path(&path);
        let created = self.vault.create(&path, content)?;
        self.remember_use(template, now);
        Ok(created.path)
    }

    /// What a template adds to the note with this title.
    pub fn insertion(
        &self,
        template: &Template,
        title: &str,
        now: &Zoned,
    ) -> Result<Insertion, TemplateError> {
        self.insertion_with(template, &self.body(template)?, title, now)
    }

    /// Like [`insertion`](Self::insertion), for a template whose text the caller has.
    pub fn insertion_with(
        &self,
        template: &Template,
        body: &str,
        title: &str,
        now: &Zoned,
    ) -> Result<Insertion, TemplateError> {
        let request = NoteRequest {
            title: Some(title.to_owned()),
            folder: Some(String::new()),
            file_name: Some("note.md".to_owned()),
        };
        let content = self.preview_body(template, body, &request, now)?.content;
        let properties = PropertyMap::read(&content).map_err(PatchError::from)?;
        self.remember_use(template, now);
        Ok(Insertion {
            properties,
            body: body_of(&content).to_owned(),
        })
    }

    /// The use only sorts the list, so the note does not fail with it.
    fn remember_use(&self, template: &Template, now: &Zoned) {
        if template.source == Some(Origin::Team) {
            return;
        }
        if let Err(error) = self.mark_used(&template.id, now) {
            log::warn!("could not remember the use of a template: {error}");
        }
    }

    pub(crate) fn vault(&self) -> &Vault {
        &self.vault
    }
}

impl Insertion {
    /// The change that puts the text at `offset` of a note, on a line of its own, and adds the
    /// properties that the note does not have.
    pub fn patch(&self, source: &str, offset: usize) -> Result<Patch, TemplateError> {
        let body_start = source.len() - body_of(source).len();
        let offset = source.floor_char_boundary(offset).max(body_start);
        let starts_line = offset == body_start || source[..offset].ends_with('\n');
        let line_break = if starts_line { "" } else { "\n" };
        let text = format!("{line_break}{}", self.body.trim_start_matches('\n'));
        let note = PropertyMap::read(source).map_err(PatchError::from)?;
        let changes = missing_property_changes(&note, &self.properties);
        let properties = patch_frontmatter(source, &changes)?;
        let mut replacements = properties.replacements().to_vec();
        match replacements.last_mut() {
            // Two insertions at one place have no order, so the text joins the properties.
            Some(last) if last.range == (offset..offset) => last.text.push_str(&text),
            _ => replacements.push(Replacement {
                range: offset..offset,
                text,
            }),
        }
        Ok(Patch::new(replacements).unwrap_or_default())
    }
}

pub(crate) fn with_creation_time(
    content: &str,
    schema: &VaultSchema,
    now: &Zoned,
) -> Result<String, TemplateError> {
    let properties = PropertyMap::read(content).map_err(PatchError::from)?;
    let time = now.timestamp().into();
    let changes = system_changes(NoteEvent::Created, schema, &properties, &time, None);
    Ok(patch_frontmatter(content, &changes)?.apply(content))
}

fn checked_name(name: &str) -> Result<String, TemplateError> {
    match name.trim() {
        "" => Err(TemplateError::NoName),
        name => Ok(name.to_owned()),
    }
}

fn description(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// The folder of a new note, with names that every system can store.
fn note_folder(text: &str) -> Result<VaultPath, TemplateError> {
    let text = text.trim().replace('\\', "/");
    if text.trim_matches('/').is_empty() {
        return Ok(VaultPath::root());
    }
    if text.starts_with('/') {
        return Err(TemplateError::OutsideVault);
    }
    let names = text.split('/').filter(|name| !name.is_empty());
    let names = names.map(FileName::parse);
    let folder = names
        .into_iter()
        .try_fold(VaultPath::root(), |folder, name| {
            Ok::<_, NameError>(folder.join(&name?))
        })?;
    if folder.is_config() {
        return Err(TemplateError::OutsideVault);
    }
    Ok(folder)
}

fn note_file_name(text: &str, title: &str) -> Result<FileName, TemplateError> {
    let name = match text.trim() {
        "" => match slug(title) {
            slug if slug.is_empty() => "untitled".to_owned(),
            slug => slug,
        },
        name => name.to_owned(),
    };
    let name = if name.to_ascii_lowercase().ends_with(".md") {
        name
    } else {
        format!("{name}.md")
    };
    if name[..name.len() - ".md".len()].trim().is_empty() {
        return Err(TemplateError::NoTitle);
    }
    Ok(FileName::parse(&name)?)
}

fn body_of(source: &str) -> &str {
    let frontmatter = markdown::Frontmatter::read(source);
    &source[frontmatter.map_or(0, |frontmatter| frontmatter.range().end)..]
}

/// The headings of a note under its properties without values.
pub(crate) fn outline_of(source: &str) -> Result<String, TemplateError> {
    let document = Document::parse(source)?;
    let headings = document
        .headings()
        .map(|heading| source[heading.resolve(heading.span)].trim_end());
    let headings: Vec<_> = headings.collect();
    let mut body = headings.join("\n\n\n");
    if !body.is_empty() {
        body.push('\n');
    }
    let properties = PropertyMap::read(source).map_err(PatchError::from)?;
    let changes = properties.keys().map(|key| PropertyChange::Set {
        key: key.to_owned(),
        value: Value::Null,
    });
    let changes: Vec<_> = changes.collect();
    Ok(patch_frontmatter(&body, &changes)?.apply(&body))
}
