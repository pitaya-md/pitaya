use std::{collections::HashSet, fs};

use import::Findings;
use serde_json::Value;
use vault::VaultPath;

use crate::{
    Finding, Graph, Hotkey, Source,
    config::{Config, text},
    date_format::from_moment,
    hotkeys::hotkeys,
};

const DATE_FORMAT: &str = "yyyy-MM-dd";
const TIME_FORMAT: &str = "HH:mm";
/// Pitaya knows these properties already.
const OWN_PROPERTIES: [&str; 3] = ["aliases", "cssclasses", "tags"];

/// The settings of an Obsidian vault that have a counterpart in Pitaya.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preferences {
    pub appearance: Appearance,
    pub attachments: Option<Attachments>,
    pub daily_notes: Option<DailyNotes>,
    pub templates: Vec<Template>,
    pub bookmarks: Vec<VaultPath>,
    pub properties: Vec<(String, PropertyKind)>,
    /// Patterns as in a `.gitignore`, for what Obsidian leaves out of its search.
    pub excluded: Vec<String>,
    pub graph: Graph,
    pub hotkeys: Vec<Hotkey>,
}

/// What the person chose for the look of Obsidian. Absent is what they left as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Appearance {
    /// The name of one of [`Source::themes`].
    pub theme: Option<String>,
    pub scheme: Option<Scheme>,
    /// A CSS color.
    pub accent: Option<String>,
    pub interface_font: Option<String>,
    pub text_font: Option<String>,
    /// In pixels.
    pub text_size: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attachments {
    NextToNote,
    /// The root of the vault is a folder too.
    Folder(VaultPath),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyNotes {
    pub folder: VaultPath,
    pub format: String,
    /// The name of one of [`Preferences::templates`].
    pub template: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    Text,
    Number,
    Checkbox,
    Date,
}

impl Source {
    /// The settings for a vault of Obsidian that is open in Pitaya itself.
    pub fn preferences(&self) -> (Preferences, Findings<Finding>) {
        let templates = self.template_paths().into_iter().filter_map(|path| {
            let bytes = fs::read(self.location_of(path)?)
                .inspect_err(|error| log::warn!("could not read the template {path}: {error}"));
            Some((path.clone(), vault::decode(bytes.ok()?).ok()?.to_string()))
        });
        let place = |path: &VaultPath| Some(path.clone());
        self.preferences_in(&VaultPath::root(), templates.collect(), place)
    }

    /// The notes that are templates.
    pub(crate) fn template_paths(&self) -> Vec<&VaultPath> {
        let config = &self.config;
        let folder = text(&config.templates, "folder").map(|folder| folder.trim_matches('/'));
        let folder = folder.and_then(|folder| VaultPath::parse(folder).ok());
        let notes = self.tree.files.iter().map(|file| &file.path);
        let notes = notes.filter(|path| path.is_markdown());
        let daily = self.daily_template();
        notes
            .filter(|path| {
                Some(*path) == daily || folder.as_ref().is_some_and(|it| path.is_within(it))
            })
            .collect()
    }

    fn daily_template(&self) -> Option<&VaultPath> {
        let template = text(self.config.daily_notes.as_ref()?, "template")?;
        self.find(template)
            .or_else(|| self.find(&format!("{template}.md")))
    }

    /// The settings after the files went into `folder`, with the texts that the templates have
    /// there. `place` says where a file went, if it did.
    pub(crate) fn preferences_in(
        &self,
        folder: &VaultPath,
        templates: Vec<(VaultPath, String)>,
        place: impl Fn(&VaultPath) -> Option<VaultPath>,
    ) -> (Preferences, Findings<Finding>) {
        let config = &self.config;
        let mut findings = Findings::default();
        let snippets = config.appearance.get("enabledCssSnippets");
        for snippet in snippets.and_then(Value::as_array).into_iter().flatten() {
            findings.add(Finding::CssSnippet, snippet.as_str().unwrap_or_default());
        }
        let mut bookmarks = Vec::new();
        self.read_bookmarks(&config.bookmarks, &place, &mut bookmarks, &mut findings);
        let preferences = Preferences {
            appearance: appearance(config),
            attachments: attachments(config, folder, &mut findings),
            daily_notes: self.daily_notes(folder, &mut findings),
            templates: convert_templates(config, templates, &mut findings),
            bookmarks,
            properties: properties(config, &mut findings),
            excluded: excluded(config, folder, &mut findings),
            graph: Graph::read(&config.graph, &mut findings),
            hotkeys: hotkeys(&config.hotkeys, &mut findings),
        };
        (preferences, findings)
    }

    fn daily_notes(
        &self,
        folder: &VaultPath,
        findings: &mut Findings<Finding>,
    ) -> Option<DailyNotes> {
        let config = match &self.config.daily_notes {
            Some(config) => config,
            None if self.config.has_core_plugin("daily-notes") => &serde_json::Map::new(),
            None => return None,
        };
        let own = text(config, "folder").unwrap_or_default();
        Some(DailyNotes {
            folder: folder.resolve(own.trim_matches('/')).ok()?,
            format: date_format(text(config, "format"), DATE_FORMAT, findings),
            template: self
                .daily_template()
                .map(|path| path.split_extension().0.to_owned()),
        })
    }

    fn read_bookmarks(
        &self,
        items: &[Value],
        place: &dyn Fn(&VaultPath) -> Option<VaultPath>,
        bookmarks: &mut Vec<VaultPath>,
        findings: &mut Findings<Finding>,
    ) {
        for item in items {
            let field = |key: &str| item.get(key).and_then(Value::as_str);
            if let Some(items) = item.get("items").and_then(Value::as_array) {
                self.read_bookmarks(items, place, bookmarks, findings);
                continue;
            }
            let note = field("path").and_then(|path| self.find(path));
            let note = note.filter(|path| path.is_markdown() && field("subpath").is_none());
            if let Some(path) = note.and_then(place) {
                bookmarks.push(path);
                continue;
            }
            let names = ["title", "query", "url", "path", "type"].into_iter();
            let name = names.filter_map(field).find(|name| !name.is_empty());
            findings.add(Finding::Bookmark, name.unwrap_or_default());
        }
    }
}

fn appearance(config: &Config) -> Appearance {
    let own = &config.appearance;
    let owned = |key| text(own, key).map(str::to_owned);
    // Obsidian keeps a list, as CSS does.
    let font = |key| {
        let first = text(own, key)?.split(',').next()?;
        let first = first.trim().trim_matches(['"', '\'']);
        (!first.is_empty()).then(|| first.to_owned())
    };
    Appearance {
        theme: owned("cssTheme"),
        scheme: match text(own, "theme") {
            Some("obsidian") => Some(Scheme::Dark),
            Some("moonstone") => Some(Scheme::Light),
            Some("system") => Some(Scheme::System),
            _ => None,
        },
        accent: owned("accentColor"),
        interface_font: font("interfaceFontFamily"),
        text_font: font("textFontFamily"),
        text_size: own.get("baseFontSize").and_then(Value::as_f64),
    }
}

fn attachments(
    config: &Config,
    folder: &VaultPath,
    findings: &mut Findings<Finding>,
) -> Option<Attachments> {
    let own = text(&config.app, "attachmentFolderPath").unwrap_or("/");
    if matches!(own, "./" | ".") {
        return Some(Attachments::NextToNote);
    }
    // A folder of its own next to each note.
    if own.starts_with("./") {
        findings.add(Finding::AttachmentFolder, own);
        return None;
    }
    let own = folder.resolve(own.trim_matches('/')).ok()?;
    Some(Attachments::Folder(own))
}

fn properties(config: &Config, findings: &mut Findings<Finding>) -> Vec<(String, PropertyKind)> {
    let types = config.property_types.iter();
    let types = types.filter(|(key, _)| {
        !OWN_PROPERTIES
            .iter()
            .any(|own| own.eq_ignore_ascii_case(key))
    });
    types
        .filter_map(|(key, kind)| {
            let kind = match kind.as_str().unwrap_or_default() {
                "text" => PropertyKind::Text,
                "number" => PropertyKind::Number,
                "checkbox" => PropertyKind::Checkbox,
                "date" => PropertyKind::Date,
                other => {
                    findings.add(Finding::PropertyType, format!("{key}: {other}"));
                    return None;
                }
            };
            Some((key.clone(), kind))
        })
        .collect()
}

/// Obsidian excludes every path that starts with one of the filters, or that a regular expression
/// between slashes finds.
fn excluded(config: &Config, folder: &VaultPath, findings: &mut Findings<Finding>) -> Vec<String> {
    let filters = config.app.get("userIgnoreFilters");
    let filters = filters.and_then(Value::as_array).into_iter().flatten();
    let filters = filters.filter_map(|filter| Some(filter.as_str()?.trim()));
    let mut patterns = Vec::new();
    for filter in filters {
        if filter.len() > 1 && filter.starts_with('/') && filter.ends_with('/') {
            findings.add(Finding::ExcludedByExpression, filter);
            continue;
        }
        let path = filter.trim_matches('/');
        let Some(path) = VaultPath::parse(path).ok().filter(|path| !path.is_root()) else {
            continue;
        };
        let Ok(path) = folder.resolve(path.as_str()) else {
            continue;
        };
        let mut pattern = "/".to_owned();
        for letter in path.as_str().chars() {
            if matches!(letter, '*' | '?' | '[' | ']' | '\\') {
                pattern.push('\\');
            }
            pattern.push(letter);
        }
        pattern.push_str(if filter.ends_with('/') { "/" } else { "*" });
        patterns.push(pattern);
    }
    patterns
}

fn convert_templates(
    config: &Config,
    templates: Vec<(VaultPath, String)>,
    findings: &mut Findings<Finding>,
) -> Vec<Template> {
    let mut names = HashSet::new();
    let templates = templates.into_iter().filter_map(|(path, body)| {
        let name = path.split_extension().0;
        names.insert(name.to_lowercase()).then(|| Template {
            name: name.to_owned(),
            body: convert_template(&body, config, findings),
        })
    });
    templates.collect()
}

/// Writes `{{title}}`, `{{date}}` and `{{time:HH}}` as Pitaya does, and leaves everything else.
fn convert_template(body: &str, config: &Config, findings: &mut Findings<Finding>) -> String {
    let mut converted = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("{{") {
        let (before, value) = rest.split_at(start);
        converted.push_str(before);
        let Some(end) = value.find("}}") else {
            rest = value;
            break;
        };
        let inner = value[2..end].trim();
        let (name, format) = match inner.split_once(':') {
            Some((name, format)) => (name.trim(), Some(format.trim())),
            None => (inner, None),
        };
        let mut moment = |key: &str, fallback: &str| {
            let format = format.or_else(|| text(&config.templates, key));
            let format = date_format(format, fallback, findings);
            format!("{{{{ now | date(\"{format}\") }}}}")
        };
        let new = match &*name.to_ascii_lowercase() {
            "title" => "{{ note.title }}".to_owned(),
            "date" => moment("dateFormat", DATE_FORMAT),
            "time" => moment("timeFormat", TIME_FORMAT),
            _ => value[..end + 2].to_owned(),
        };
        converted.push_str(&new);
        rest = &value[end + 2..];
    }
    converted + rest
}

fn date_format(moment: Option<&str>, fallback: &str, findings: &mut Findings<Finding>) -> String {
    let Some(moment) = moment.filter(|format| !format.is_empty()) else {
        return fallback.to_owned();
    };
    from_moment(moment).unwrap_or_else(|| {
        findings.add(Finding::DateFormat, moment);
        fallback.to_owned()
    })
}
