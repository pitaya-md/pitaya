use std::collections::BTreeMap;

use css::{Environment, FromCss, Url};
use icons::IconName;

use crate::tokens::Reader;
use crate::{FileKind, Issue, StylesheetPath, ThemeFile};

/// Where a theme can put an icon of its own. Each place has one variable, and keeps the icon of the
/// app while the variable is not set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IconPlace {
    /// In the box of a task that is not done, which the app leaves empty.
    OpenTask,
    DoneTask,
    /// The marker of a list without numbers.
    Bullet,
    /// A folder in the list of files, and a closed one where the open one has an icon of its own.
    Folder,
    OpenFolder,
    /// Any file in the list of files.
    File,
    /// Before a row that holds others, while they are hidden. It turns when they show, unless the open
    /// one has an icon of its own.
    Arrow,
    OpenArrow,
    /// Before the title of a callout of this type.
    Callout(Box<str>),
}

/// Those of callouts have the type between a prefix and a suffix.
const VARIABLES: [(IconPlace, &str); 8] = [
    (IconPlace::OpenTask, "--task-checkbox-icon"),
    (IconPlace::DoneTask, "--task-checkbox-checked-icon"),
    (IconPlace::Bullet, "--list-bullet-icon"),
    (IconPlace::Folder, "--file-tree-folder-icon"),
    (IconPlace::OpenFolder, "--file-tree-folder-open-icon"),
    (IconPlace::File, "--file-tree-file-icon"),
    (IconPlace::Arrow, "--tree-arrow-icon"),
    (IconPlace::OpenArrow, "--tree-arrow-open-icon"),
];
const CALLOUT: [&str; 2] = ["--callout-", "-icon"];

impl IconPlace {
    pub fn variable(&self) -> String {
        if let Self::Callout(kind) = self {
            return CALLOUT.join(kind);
        }
        let mut variables = VARIABLES.iter();
        let own = variables.find(|(place, _)| place == self);
        own.map(|(_, name)| (*name).to_owned()).unwrap_or_default()
    }

    /// Whose icon the place has when it has none of its own.
    pub fn stand_in(&self) -> Option<Self> {
        (*self == Self::OpenFolder).then_some(Self::Folder)
    }

    pub fn of_variable(name: &str) -> Option<Self> {
        let [prefix, suffix] = CALLOUT;
        let kind = name.strip_prefix(prefix);
        if let Some(kind) = kind.and_then(|name| name.strip_suffix(suffix)) {
            return Some(Self::Callout(kind.into()));
        }
        let own = VARIABLES.into_iter().find(|(_, known)| *known == name);
        own.map(|(place, _)| place)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeIcon {
    /// May still be missing or damaged.
    File(ThemeFile),
    Named(IconName),
}

/// The icons that a theme replaces.
pub type ThemeIcons = BTreeMap<IconPlace, ThemeIcon>;

/// The value of a variable for an icon.
enum Written {
    None,
    Address(Url),
    Named(IconName),
}

impl FromCss for Written {
    fn from_css(source: &str, environment: &Environment) -> Option<Self> {
        let source = source.trim();
        if source.starts_with("lucide-") {
            return IconName::from_lucide(source).map(Self::Named);
        }
        let address = Option::<Url>::from_css(source, environment)?;
        Some(address.map_or(Self::None, Self::Address))
    }
}

/// Reads the icons with the paths that `sheet` names them by, and what is not a file of the theme.
pub(crate) fn icons_of(
    reader: &mut Reader<'_>,
    sheet: &StylesheetPath,
) -> (ThemeIcons, Vec<(Box<str>, Issue)>) {
    let (mut icons, mut outside) = (ThemeIcons::new(), Vec::new());
    for name in reader.names_starting_with("--") {
        let Some(place) = IconPlace::of_variable(name) else {
            continue;
        };
        let address = match reader.value(name) {
            Some(Written::Address(address)) => address,
            Some(Written::Named(icon)) => {
                icons.insert(place, ThemeIcon::Named(icon));
                continue;
            }
            Some(Written::None) | None => continue,
        };
        match ThemeFile::new(address.as_str(), sheet, FileKind::Icon) {
            Some(file) => {
                icons.insert(place, ThemeIcon::File(file));
            }
            None => outside.push((name.into(), Issue::IconOutside(name.into()))),
        }
    }
    (icons, outside)
}
