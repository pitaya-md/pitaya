//! Turns a theme for Obsidian into one of Pitaya, which knows nothing of where it came from.

mod convert;
mod data_url;
mod fit;
mod fonts;
mod icons;
mod options;
mod page;
mod pictures;
mod rules;
mod style_settings;

use language::tr;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Map, Value, json};

use crate::config::{object, text};

pub use fonts::{FontReason, LeftOutFont};
pub use icons::{IconReason, LeftOutIcon};
pub use options::LeftOutOptions;
pub use pictures::PictureReason;

const FOLDER: &str = "themes";
const PLUGINS: &str = "plugins";
const MANIFEST: &str = "manifest.json";
/// What Pitaya reads.
const CONVERTED_MANIFEST: &str = "pitaya.json";
const STYLESHEET: &str = "theme.css";
/// The largest of the hundred most downloaded themes has 5.5 MB, most of it fonts and pictures.
const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// A theme in the folder of Obsidian. Its stylesheet is read when it is converted.
#[derive(Clone, Debug)]
pub struct ObsidianTheme {
    folder: PathBuf,
    /// The name of its folder, which is what Obsidian knows it by.
    pub name: String,
    manifest: Map<String, Value>,
    /// What the plugin Style Settings keeps for all themes, when it is on.
    chosen: Option<Arc<Map<String, Value>>>,
}

/// The files of a theme of Pitaya.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertedTheme {
    /// What the settings of Pitaya call it, and a good name for its folder.
    pub id: String,
    pub files: [(&'static str, String); 3],
    /// The fonts, icons and pictures that it brings, by their paths in its folder.
    pub assets: Vec<(String, Vec<u8>)>,
    pub left_out_fonts: Vec<LeftOutFont>,
    pub left_out_icons: Vec<LeftOutIcon>,
    pub left_out_pictures: Vec<PictureReason>,
    /// What the person chose for the options of the theme, by the id of the option.
    pub choices: Map<String, Value>,
    pub left_out: LeftOutOptions,
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("{}", tr!("its stylesheet could not be read: {error}", error = .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("its stylesheet is a link or too large"))]
    Refused,
    #[error("{}", tr!("it changes nothing that Pitaya has"))]
    NothingInCommon,
}

impl ObsidianTheme {
    /// The themes in a `.obsidian` folder, by name.
    pub(crate) fn all_in(config: &Path, plugins: &[String]) -> Vec<Self> {
        let has_options = plugins.iter().any(|plugin| plugin == style_settings::ID);
        let chosen = has_options.then(|| {
            let folder = config.join(PLUGINS).join(style_settings::ID);
            Arc::new(object(&folder, "data.json").unwrap_or_default())
        });
        let entries = match fs::read_dir(config.join(FOLDER)) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("could not read the themes of Obsidian: {error}");
                }
                return Vec::new();
            }
        };
        let entries = entries.filter_map(Result::ok);
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        let mut themes: Vec<_> = folders
            .filter_map(|entry| {
                let folder = entry.path();
                let name = entry.file_name().into_string().ok()?;
                let is_theme = !name.starts_with('.') && folder.join(STYLESHEET).exists();
                is_theme.then(|| Self {
                    manifest: object(&folder, MANIFEST).unwrap_or_default(),
                    name,
                    folder,
                    chosen: chosen.clone(),
                })
            })
            .collect();
        themes.sort_by(|a, b| a.name.cmp(&b.name));
        themes
    }

    /// What Pitaya calls the theme once it is converted. The first part keeps it apart from themes
    /// that were made for Pitaya. Names that differ only in signs or case have the same.
    pub fn id(&self) -> String {
        let mut id = "obsidian".to_owned();
        let words = self.name.split(|c: char| !c.is_ascii_alphanumeric());
        for word in words.filter(|word| !word.is_empty()) {
            id.push('-');
            id.push_str(&word.to_ascii_lowercase());
        }
        if !self.name.is_ascii() {
            for letter in self.name.chars().filter(|letter| !letter.is_ascii()) {
                id.push_str(&format!("-{:x}", u32::from(letter)));
            }
        }
        id
    }

    /// Whether the person changed an option of any theme in Obsidian.
    pub fn has_choices(&self) -> bool {
        let chosen = self.chosen.as_ref();
        chosen.is_some_and(|chosen| !chosen.is_empty())
    }

    /// What people see it called in Pitaya.
    pub fn display_name(&self) -> String {
        format!("{} (Obsidian)", self.name)
    }

    /// Blocks for as long as it takes to read the stylesheet, try each of its options and unpack its
    /// fonts, icons and pictures. `id` is what the settings of Pitaya call the theme.
    pub fn convert(&self, id: &str) -> Result<ConvertedTheme, ThemeError> {
        let source = self.stylesheet()?;
        let converted = options::convert(&source, self.chosen.as_deref());
        let mut stylesheets = converted.stylesheets;
        if stylesheets.iter().all(String::is_empty) {
            return Err(ThemeError::NothingInCommon);
        }
        let icons = icons::take(&mut stylesheets);
        let fonts = fonts::take(&source, &self.folder, &mut stylesheets);
        let [light, dark] = stylesheets;
        let mut manifest = json!({
            "id": id,
            "name": id,
            "displayName": self.display_name(),
            "author": text(&self.manifest, "author").unwrap_or("Unknown"),
            "version": text(&self.manifest, "version").unwrap_or("0.0.0"),
            "colorschemes": { "light": "light.css", "dark": "dark.css" },
        });
        if !converted.options.is_empty() {
            manifest["options"] = converted.options.into();
        }
        Ok(ConvertedTheme {
            choices: converted.choices,
            left_out: converted.left_out,
            assets: [fonts.files, icons.files, converted.pictures.files].concat(),
            left_out_fonts: fonts.left_out,
            left_out_icons: icons.left_out,
            left_out_pictures: converted.pictures.left_out,
            files: [
                ("light.css", light),
                ("dark.css", dark),
                (CONVERTED_MANIFEST, format!("{manifest:#}\n")),
            ],
            id: id.to_owned(),
        })
    }

    fn stylesheet(&self) -> Result<String, ThemeError> {
        let location = self.folder.join(STYLESHEET);
        let metadata = fs::symlink_metadata(&location)?;
        if !metadata.is_file() || metadata.len() > MOST_BYTES {
            return Err(ThemeError::Refused);
        }
        Ok(String::from_utf8_lossy(&fs::read(&location)?).into_owned())
    }
}
