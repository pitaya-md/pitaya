use std::ops::RangeInclusive;
use std::sync::Arc;

use css::{FontSource, Stylesheet};

use crate::{Diagnostic, FileKind, Issue, StylesheetPath, ThemeFile};

/// A font that a theme brings in its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeFont {
    /// What the theme calls the family. Letter case makes no difference.
    pub family: Arc<str>,
    pub file: ThemeFile,
    /// A single weight, except in a font that holds all from one to another.
    pub weight: RangeInclusive<f32>,
    pub is_italic: bool,
}

pub(crate) fn fonts_of(
    sheet: &Stylesheet,
    path: &StylesheetPath,
) -> (Vec<ThemeFont>, Vec<Diagnostic>) {
    let (mut fonts, mut outside) = (Vec::new(), Vec::new());
    for face in sheet.font_faces() {
        let mut files = face.sources.iter().filter_map(|source| match source {
            FontSource::Url(address) => ThemeFile::new(address, path, FileKind::Font),
            FontSource::Local(_) => None,
        });
        match files.next() {
            Some(file) => fonts.push(ThemeFont {
                family: face.family.clone(),
                file,
                weight: face.weight.clone(),
                is_italic: face.is_italic,
            }),
            None => outside.push(Diagnostic {
                location: face.location.clone(),
                issue: Issue::FontOutside(face.family.as_ref().into()),
            }),
        }
    }
    (fonts, outside)
}
