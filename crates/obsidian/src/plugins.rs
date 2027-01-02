//! The plugins that are installed in Obsidian. Their files are copied and never run here.

use language::tr;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};

use crate::config::{object, text};

/// Where Obsidian keeps plugins, from the folder of a vault. Pitaya looks for them there too.
pub const PLUGIN_FOLDER: &str = ".obsidian/plugins";

const FOLDER: &str = "plugins";
const MANIFEST: &str = "manifest.json";
/// Without it there is nothing to run.
const CODE: &str = "main.js";
/// The largest of the hundred most downloaded plugins has 15 MB, before it keeps data of its own.
const MOST_BYTES: u64 = 100 * 1024 * 1024;
const MOST_FILES: usize = 5_000;
const MOST_FOLDERS_DEEP: usize = 16;
/// What a developer has next to the plugin, and the plugin does not need.
const DEVELOPMENT: &str = "node_modules";
const TRIED: &str = include_str!("plugins/tried.txt");

/// A plugin in the folder of Obsidian.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObsidianPlugin {
    location: PathBuf,
    /// Safe as the name of a folder.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Whether it was turned on in Obsidian.
    pub was_on: bool,
}

/// What is known from running the most downloaded plugins in Pitaya.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    Starts,
    DoesNotStart,
    /// Nobody tried this version. What another one did says little about it.
    NotTried,
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{}", tr!("its files are more than {size} MB", size = MOST_BYTES / 1024 / 1024))]
    TooLarge,
    #[error("{}", tr!("it has too many files"))]
    TooManyFiles,
    #[error("{}", tr!("it has no {CODE}"))]
    NoCode,
}

impl ObsidianPlugin {
    /// The plugins in a `.obsidian` folder, by name. A folder without a valid manifest is none, as
    /// in Obsidian.
    pub(crate) fn all_in(config: &Path, turned_on: &[String]) -> Vec<Self> {
        let folder = config.join(FOLDER);
        if config.is_symlink() || folder.is_symlink() {
            log::warn!("the plugins of Obsidian are behind a link and stay where they are");
            return Vec::new();
        }
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("could not read the plugins of Obsidian: {error}");
                }
                return Vec::new();
            }
        };
        let entries = entries.filter_map(Result::ok);
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        let mut plugins: Vec<Self> = folders
            .filter_map(|entry| Self::read(entry.path(), turned_on))
            .collect();
        plugins.sort_by_cached_key(|plugin| (plugin.name.to_lowercase(), plugin.location.clone()));
        plugins
    }

    fn read(location: PathBuf, turned_on: &[String]) -> Option<Self> {
        if !is_file(&location.join(MANIFEST)) {
            return None;
        }
        let manifest: Map<String, Value> = object(&location, MANIFEST)?;
        let id = text(&manifest, "id").filter(|id| is_safe(id))?.to_owned();
        Some(Self {
            name: text(&manifest, "name").unwrap_or(&id).to_owned(),
            version: text(&manifest, "version").unwrap_or_default().to_owned(),
            was_on: turned_on.contains(&id),
            id,
            location,
        })
    }

    /// Copies the files into the empty folder `target`, with the settings of the plugin. Links and
    /// hidden files stay behind.
    pub fn copy_to(&self, target: &Path) -> Result<(), PluginError> {
        let mut room = Room {
            bytes: MOST_BYTES,
            files: MOST_FILES,
        };
        copy_folder(&self.location, target, MOST_FOLDERS_DEEP, &mut room)?;
        match target.join(CODE).is_file() {
            true => Ok(()),
            false => Err(PluginError::NoCode),
        }
    }

    /// Whether the file that Obsidian runs is there. Without it the plugin cannot be turned on.
    pub fn has_code(&self) -> bool {
        is_file(&self.location.join(CODE))
    }

    pub fn trial(&self) -> Trial {
        let mut tried = TRIED.lines().filter_map(|line| {
            let mut words = line.split(' ');
            Some((words.next()?, words.next()?, words.next()?))
        });
        match tried.find(|(id, version, _)| *id == self.id && *version == self.version) {
            Some((_, _, "starts")) => Trial::Starts,
            Some(_) => Trial::DoesNotStart,
            None => Trial::NotTried,
        }
    }
}

/// Whether there is a file at a path, and not a link to one.
fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Whether an id names one folder on every system, and nothing outside of it.
fn is_safe(id: &str) -> bool {
    let is_allowed = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    let is_name = !id.is_empty() && !id.starts_with('.') && !id.ends_with('.');
    is_name && id.len() <= 128 && id.chars().all(is_allowed) && !is_windows_device(id)
}

/// Windows opens a device in place of a file with such a name, whatever comes after a dot.
fn is_windows_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    let is_port = |prefix| {
        let number = stem.strip_prefix(prefix);
        number.is_some_and(|number: &str| matches!(number.as_bytes(), [b'1'..=b'9']))
    };
    matches!(&*stem, "con" | "prn" | "aux" | "nul") || is_port("com") || is_port("lpt")
}

struct Room {
    bytes: u64,
    files: usize,
}

fn copy_folder(from: &Path, to: &Path, levels: usize, room: &mut Room) -> Result<(), PluginError> {
    let levels = levels.checked_sub(1).ok_or(PluginError::TooManyFiles)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') || name == DEVELOPMENT {
            continue;
        }
        let kind = entry.file_type()?;
        if !kind.is_dir() && !kind.is_file() {
            continue;
        }
        room.files = room.files.checked_sub(1).ok_or(PluginError::TooManyFiles)?;
        let target = to.join(&name);
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_folder(&entry.path(), &target, levels, room)?;
            continue;
        }
        let mut file = fs::File::open(entry.path())?.take(room.bytes + 1);
        let copied = io::copy(&mut file, &mut fs::File::create_new(&target)?)?;
        room.bytes = room
            .bytes
            .checked_sub(copied)
            .ok_or(PluginError::TooLarge)?;
    }
    Ok(())
}
