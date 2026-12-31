use std::collections::HashSet;

use css::{BackgroundSize, Declaration, Keyword, Length, Longhand, Stylesheet, Value};

use crate::hooks::{Hook, HookState, HookStyle, HookStyles, Properties};
use crate::{Diagnostic, FileKind, Issue, StylesheetPath, ThemeFile};

/// How a picture takes the size of the place that it fills, always from its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureFit {
    #[default]
    Cover,
    Contain,
    Stretch,
}

/// A picture behind a part of the window, whose file may still be missing or damaged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub file: ThemeFile,
    pub fit: PictureFit,
}

impl Hook {
    /// Whether the hook can have a picture behind everything that is in it.
    pub const fn holds_picture(self) -> bool {
        matches!(
            self,
            Self::AppShell | Self::AppSidebar | Self::AppMain | Self::MarkdownSurface
        )
    }
}

impl PictureFit {
    fn of(style: &Properties) -> Option<Self> {
        let full = Some(Length::percent(100.));
        match style.get(Longhand::BackgroundSize) {
            None | Some(Value::Initial) => Some(Self::Cover),
            Some(Value::BackgroundSize(size)) => match *size {
                BackgroundSize::Cover => Some(Self::Cover),
                BackgroundSize::Contain => Some(Self::Contain),
                BackgroundSize::Sides { width, height } => {
                    (width == full && height == full).then_some(Self::Stretch)
                }
            },
            Some(_) => None,
        }
    }
}

fn picture_of(hook: Hook, style: &HookStyle, sheet: &StylesheetPath) -> Option<Picture> {
    let style = style.properties(HookState::Rest);
    let Some(Value::Url(address)) = style.get(Longhand::BackgroundImage) else {
        return None;
    };
    let is_text = style.get(Longhand::BackgroundClip) == Some(&Value::Keyword(Keyword::Text));
    if !hook.holds_picture() || is_text {
        return None;
    }
    Some(Picture {
        file: ThemeFile::new(address.as_str(), sheet, FileKind::Picture)?,
        fit: PictureFit::of(style)?,
    })
}

pub(crate) fn pictures_of(hooks: &HookStyles, sheet: &StylesheetPath) -> Vec<(Hook, Picture)> {
    hooks
        .iter()
        .filter_map(|(hook, style)| Some((hook, picture_of(hook, style, sheet)?)))
        .collect()
}

/// The files that the backgrounds of a stylesheet name, and the ones that are not in the theme.
pub(crate) fn picture_files(
    sheet: &Stylesheet,
    path: &StylesheetPath,
) -> (Vec<ThemeFile>, Vec<Diagnostic>) {
    let (mut files, mut outside) = (Vec::new(), Vec::new());
    let is_background = |declaration: &&Declaration| {
        ["background", "background-image"].contains(&declaration.name())
    };
    let mut variables: HashSet<&str> = HashSet::new();
    let mut found = sheet
        .declarations()
        .filter(is_background)
        .collect::<Vec<_>>();
    let mut next = 0;
    while let Some(declaration) = found.get(next) {
        next += 1;
        for name in declaration.references() {
            if variables.insert(name) {
                let values = sheet.declarations();
                found.extend(values.filter(|declaration| declaration.name() == name));
            }
        }
    }
    for declaration in found {
        for address in declaration.urls() {
            match ThemeFile::new(address.as_str(), path, FileKind::Picture) {
                Some(file) if files.contains(&file) => {}
                Some(file) => files.push(file),
                None => outside.push(Diagnostic {
                    location: sheet.location_of(declaration),
                    issue: Issue::PictureOutside(address.as_str().into()),
                }),
            }
        }
    }
    (files, outside)
}
