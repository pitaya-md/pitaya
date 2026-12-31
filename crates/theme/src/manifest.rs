use std::fmt;
use std::sync::Arc;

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
    pub author_url: Option<Url>,
    pub version: Arc<str>,
    pub min_app_version: Option<Arc<str>>,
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
    #[error("Theme manifest is not valid JSON")]
    InvalidJson(#[from] serde_json::Error),
    #[error("{}", join(.0))]
    Invalid(Vec<ManifestIssue>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ManifestIssue {
    #[error("Theme manifest must be an object")]
    NotAnObject,
    #[error("`{0}` must be an object")]
    ExpectedObject(&'static str),
    #[error("`{0}` must be a non-empty string")]
    ExpectedText(&'static str),
    #[error(
        "`name` must hold only lowercase letters, digits and hyphens, and not start with a hyphen"
    )]
    InvalidName,
    #[error("`authorUrl` must be a URL")]
    InvalidAuthorUrl,
    #[error("Dark theme path must be relative and safe")]
    UnsafeDarkPath,
    #[error("Light theme path must be relative and safe")]
    UnsafeLightPath,
}

impl Manifest {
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
    let author_url = optional("authorUrl");
    let min_app_version = optional("minAppVersion");

    if name.as_deref().is_some_and(|name| !is_theme_name(name)) {
        issues.push(ManifestIssue::InvalidName);
    }
    let author_url = author_url.and_then(|url| {
        let url = Url::parse(&url).ok();
        if url.is_none() {
            issues.push(ManifestIssue::InvalidAuthorUrl);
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
        author_url,
        version: version?,
        min_app_version,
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
