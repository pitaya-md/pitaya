use jiff::Zoned;
use markdown::{PropertyChange, Value, patch_frontmatter};
use properties::VaultSchema;
use vault::VaultPath;

use crate::{
    Library, NoteRequest, TemplateError,
    library::with_creation_time,
    render::{ISO_DATE, format_date, iso_time},
};

/// Where the note of a day goes and what is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyNotes {
    pub folder: String,
    /// The name of the note, with the tokens of [`format_date`]. It can have folders.
    pub format: String,
    /// Empty for no template.
    pub template_id: String,
}

impl Default for DailyNotes {
    fn default() -> Self {
        Self {
            folder: "Daily".to_owned(),
            format: ISO_DATE.to_owned(),
            template_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyNote {
    pub path: VaultPath,
    /// Whether the note did not exist before.
    pub is_new: bool,
}

impl DailyNotes {
    /// The path of the note for a day, whether it exists or not.
    pub fn path(&self, day: &Zoned) -> Result<VaultPath, TemplateError> {
        let name = format_date(&day.datetime(), &self.format);
        let path = format!("{}/{name}", self.folder.trim_matches('/'));
        let path = path.trim_start_matches('/');
        let has_extension = path.to_ascii_lowercase().ends_with(".md");
        let extension = if has_extension { "" } else { ".md" };
        Ok(VaultPath::parse(&format!("{path}{extension}"))?)
    }
}

impl Library {
    /// Finds the note of a day, or makes it from the template. Without a template, or with one that
    /// cannot be rendered, the note has the date, the tag `daily` and a title.
    pub fn daily_note(
        &self,
        settings: &DailyNotes,
        schema: &VaultSchema,
        now: &Zoned,
    ) -> Result<DailyNote, TemplateError> {
        let path = settings.path(now)?;
        let vault = self.vault();
        if let Some(entry) = vault.snapshot().entry(&path) {
            return Ok(DailyNote {
                path: entry.path().clone(),
                is_new: false,
            });
        }
        let content = match self.daily_template(settings, &path, now) {
            Some(content) => content,
            None => default_content(&path, schema, now)?,
        };
        match vault.create(&path, content) {
            Ok(created) => Ok(DailyNote {
                path: created.path,
                is_new: true,
            }),
            Err(vault::Error::AlreadyExists(path)) => Ok(DailyNote {
                path,
                is_new: false,
            }),
            Err(error) => Err(error.into()),
        }
    }

    fn daily_template(
        &self,
        settings: &DailyNotes,
        path: &VaultPath,
        now: &Zoned,
    ) -> Option<String> {
        if settings.template_id.is_empty() {
            return None;
        }
        let request = NoteRequest {
            title: Some(path.split_extension().0.to_owned()),
            folder: Some(path.parent().unwrap_or_else(VaultPath::root).to_string()),
            file_name: Some(path.name().to_owned()),
        };
        let preview = self
            .template(&settings.template_id)
            .and_then(|template| self.preview(&template, &request, now));
        preview
            .inspect_err(|error| log::warn!("made a daily note without its template: {error}"))
            .ok()
            .map(|preview| preview.content)
    }
}

fn default_content(
    path: &VaultPath,
    schema: &VaultSchema,
    now: &Zoned,
) -> Result<String, TemplateError> {
    let set = |key: &str, value| PropertyChange::Set {
        key: key.to_owned(),
        value,
    };
    let changes = [
        set("created", Value::String(iso_time(now))),
        set(
            "date",
            Value::String(format_date(&now.datetime(), ISO_DATE)),
        ),
        set("tags", Value::List(vec![Value::String("daily".to_owned())])),
    ];
    let body = format!("\n# {}\n\n", path.split_extension().0);
    let content = patch_frontmatter(&body, &changes)?.apply(&body);
    with_creation_time(&content, schema, now)
}
