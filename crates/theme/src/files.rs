use std::sync::Arc;

use css::{ColorScheme, Declaration, Stylesheet};

use crate::fonts::{ThemeFont, fonts_of};
use crate::pictures::picture_files;
use crate::{Manifest, StylesheetPath};

/// A path inside the theme package, with `/` between segments.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThemeFile(Arc<str>);

/// What a theme brings a file for, which its extension has to fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    Font,
    Icon,
    Picture,
}

impl FileKind {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Font => &[".ttf", ".otf"],
            Self::Icon => &[".svg"],
            Self::Picture => &[".png", ".jpg", ".jpeg", ".webp", ".svg"],
        }
    }
}

impl ThemeFile {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `None` for an address outside the theme and for other kinds of files.
    pub(crate) fn new(address: &str, sheet: &StylesheetPath, kind: FileKind) -> Option<Self> {
        let ends_with = |ending: &&str| {
            let start = address.len().checked_sub(ending.len());
            let end = start.and_then(|start| address.get(start..));
            end.is_some_and(|end| end.eq_ignore_ascii_case(ending))
        };
        let is_plain = !address.contains([':', '\\', '?', '#', '%']) && !address.starts_with('/');
        if !is_plain || !kind.extensions().iter().any(ends_with) {
            return None;
        }
        let mut segments: Vec<_> = sheet.as_str().split('/').collect();
        segments.pop();
        for segment in address.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop()?;
                }
                name => segments.push(name),
            }
        }
        Some(Self(segments.join("/").into()))
    }
}

/// The files that the stylesheet of one variant names, besides itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeFiles {
    pub fonts: Vec<ThemeFont>,
    /// Also those that only an option of the theme asks for.
    pub icons: Vec<ThemeFile>,
    pub pictures: Vec<ThemeFile>,
}

impl ThemeFiles {
    pub fn named_by(manifest: &Manifest, scheme: ColorScheme, source: &str) -> Self {
        // Reading a whole stylesheet takes long, and most themes name none.
        if !source.to_ascii_lowercase().contains("url(") {
            return Self::default();
        }
        let path = manifest.stylesheet(scheme);
        let sheet = Stylesheet::parse(path.as_str(), source);
        let mut icons = Vec::new();
        let variables = sheet
            .declarations()
            .filter(|declaration| declaration.is_custom_property());
        for url in variables.flat_map(Declaration::urls) {
            if let Some(icon) = ThemeFile::new(url.as_str(), path, FileKind::Icon)
                && !icons.contains(&icon)
            {
                icons.push(icon);
            }
        }
        Self {
            fonts: fonts_of(&sheet, path).0,
            icons,
            pictures: picture_files(&sheet, path).0,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &ThemeFile> {
        let fonts = self.fonts.iter().map(|font| &font.file);
        fonts.chain(&self.icons).chain(&self.pictures)
    }
}
