use language::tr;
use std::path::Path;
use std::sync::Arc;
use std::{fmt, fs, io};

use css::ColorScheme;
use serde_json::{Map, Value};
use thiserror::Error;
use url::Url;

use crate::options::read_options;
use crate::{OptionIssue, ThemeOption, scheme_name};

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub display_name: Arc<str>,
    pub author: Arc<str>,
    pub website: Option<Url>,
    pub version: Arc<str>,
    pub requires: Option<Arc<str>>,
    pub colorschemes: Colorschemes,
    pub options: Vec<ThemeOption>,
    /// Why some options are left out.
    pub option_issues: Vec<OptionIssue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colorschemes {
    pub dark: StylesheetPath,
    pub light: StylesheetPath,
}

/// A path inside the theme package, with `/` between segments.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StylesheetPath(Arc<str>);

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("{}", tr!("Theme manifest is not valid JSON"))]
    InvalidJson(#[from] serde_json::Error),
    #[error("{}", join(.0))]
    Invalid(Vec<ManifestIssue>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ManifestIssue {
    #[error("{}", tr!("Theme manifest must be an object"))]
    NotAnObject,
    #[error("{}", tr!("`{field}` must be an object", field = .0))]
    ExpectedObject(&'static str),
    #[error("{}", tr!("`{field}` must be a non-empty string", field = .0))]
    ExpectedText(&'static str),
    #[error(
        "{}", tr!("`name` must hold only lowercase letters, digits and hyphens, and not start \
                   with a hyphen"))]
    InvalidName,
    #[error("{}", tr!("`website` must be a URL"))]
    InvalidWebsite,
    #[error("{}", tr!("Dark theme path must be relative and safe"))]
    UnsafeDarkPath,
    #[error("{}", tr!("Light theme path must be relative and safe"))]
    UnsafeLightPath,
}

/// What themes had before `pitaya.json`. Vaults have some that were made of themes of Obsidian.
const EARLIER_FILE: &str = "manifest.json";

impl Manifest {
    pub const FILE: &str = "pitaya.json";

    /// The text of the manifest in the folder of a theme.
    pub fn read_in(folder: &Path) -> io::Result<String> {
        match fs::read_to_string(folder.join(Self::FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::read_to_string(folder.join(EARLIER_FILE)).map_err(|_| error)
            }
            source => source,
        }
    }

    pub fn parse(source: &str) -> Result<Self, ManifestError> {
        let value: Value = serde_json::from_str(source)?;
        let Value::Object(fields) = &value else {
            return Err(ManifestError::Invalid(vec![ManifestIssue::NotAnObject]));
        };
        let mut issues = Vec::new();
        let manifest = read(fields, &mut issues);
        match manifest {
            Some(manifest) if issues.is_empty() => Ok(manifest),
            _ => Err(ManifestError::Invalid(issues)),
        }
    }

    pub fn stylesheet(&self, scheme: ColorScheme) -> &StylesheetPath {
        match scheme {
            ColorScheme::Light => &self.colorschemes.light,
            ColorScheme::Dark => &self.colorschemes.dark,
        }
    }

    /// The name of one variant, which is also its `theme-` class on `body`.
    pub fn theme_name(&self, scheme: ColorScheme) -> String {
        format!("{}-{}", self.name, scheme_name(scheme))
    }
}

impl StylesheetPath {
    pub fn new(path: &str) -> Option<Self> {
        let path = path.replace('\\', "/");
        let path = path.trim();
        let has_drive =
            matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
        if path.starts_with('/') || has_drive {
            return None;
        }
        let segments: Vec<_> = path
            .split('/')
            .filter(|segment| !matches!(*segment, "" | "."))
            .collect();
        if segments.is_empty() || segments.contains(&"..") {
            return None;
        }
        Some(Self(segments.join("/").into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StylesheetPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Reads every field before giving up, so that authors see all problems at once.
fn read(fields: &Map<String, Value>, issues: &mut Vec<ManifestIssue>) -> Option<Manifest> {
    let mut text = |field: &'static str| -> Option<Arc<str>> {
        let text = fields.get(field).and_then(Value::as_str);
        let text = text.filter(|text| !text.is_empty());
        if text.is_none() {
            issues.push(ManifestIssue::ExpectedText(field));
        }
        text.map(Arc::from)
    };
    let id = text("id");
    let name = text("name");
    let display_name = text("displayName");
    let author = text("author");
    let version = text("version");
    let mut optional = |field| fields.contains_key(field).then(|| text(field)).flatten();
    let website = optional("website");
    let requires = optional("requires");

    if name.as_deref().is_some_and(|name| !is_theme_name(name)) {
        issues.push(ManifestIssue::InvalidName);
    }
    let website = website.and_then(|url| {
        let url = Url::parse(&url).ok();
        if url.is_none() {
            issues.push(ManifestIssue::InvalidWebsite);
        }
        url
    });
    let colorschemes = read_colorschemes(fields, issues);
    let (options, option_issues) = read_options(fields.get("options"));
    Some(Manifest {
        id: id?,
        name: name?,
        display_name: display_name?,
        author: author?,
        website,
        version: version?,
        requires,
        colorschemes: colorschemes?,
        options,
        option_issues,
    })
}

fn read_colorschemes(
    fields: &Map<String, Value>,
    issues: &mut Vec<ManifestIssue>,
) -> Option<Colorschemes> {
    let Some(Value::Object(paths)) = fields.get("colorschemes") else {
        issues.push(ManifestIssue::ExpectedObject("colorschemes"));
        return None;
    };
    let mut path = |scheme, issue| {
        let path = paths.get(scheme).and_then(Value::as_str);
        let path = path.and_then(StylesheetPath::new);
        if path.is_none() {
            issues.push(issue);
        }
        path
    };
    let dark = path("dark", ManifestIssue::UnsafeDarkPath);
    let light = path("light", ManifestIssue::UnsafeLightPath);
    Some(Colorschemes {
        dark: dark?,
        light: light?,
    })
}

fn is_theme_name(name: &str) -> bool {
    let is_word = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.bytes().next().is_some_and(is_word)
        && name.bytes().all(|byte| is_word(byte) || byte == b'-')
}

fn join(issues: &[ManifestIssue]) -> String {
    let messages: Vec<_> = issues.iter().map(ToString::to_string).collect();
    messages.join("; ")
}
