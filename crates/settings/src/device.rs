use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use parking_lot::Mutex;
use serde_json::{Map, Value};

use crate::{
    DeviceSettings, Error, Result,
    file::{SettingsFile, read_object},
};

/// The file of [`DeviceSettings`], in the folder where the app keeps its own files.
///
/// `load` and `update` read from the disk, so call them from a background task. A file that is not a
/// JSON object is an error for both and stays as it is.
#[derive(Clone, Debug)]
pub struct DeviceFile {
    location: PathBuf,
    /// Held from reading to writing, so that two changes at once both arrive.
    writing: Arc<Mutex<()>>,
}

/// Reports changes of the file until it is dropped.
pub struct Watcher {
    _source: RecommendedWatcher,
}

const FILE_NAME: &str = "settings.json";

impl DeviceFile {
    pub fn in_folder(folder: &Path) -> Self {
        Self {
            location: folder.join(FILE_NAME),
            writing: Arc::default(),
        }
    }

    pub fn load(&self) -> Result<DeviceSettings> {
        Ok(DeviceSettings::read(&read_object(&self.location)?))
    }

    /// Changes the file and returns the settings after that.
    pub fn update(&self, change: impl FnOnce(&mut DeviceSettings)) -> Result<DeviceSettings> {
        let _writing = self.writing.lock();
        let before = read_object(&self.location)?;
        let mut stored = before.clone();
        let settings = DeviceSettings::change(&mut stored, change);
        if stored != before {
            self.write(&stored).map_err(|source| self.failed(source))?;
        }
        Ok(settings)
    }

    /// Calls `on_change` from another thread when any program may have changed the file.
    pub fn watch(&self, on_change: impl Fn() + Send + 'static) -> Result<Watcher> {
        let folder = self.folder();
        fs::create_dir_all(folder).map_err(|source| self.failed(source))?;
        let is_settings = |path: &PathBuf| path.file_name().is_some_and(|name| name == FILE_NAME);
        let report = move |event: notify::Result<notify::Event>| match event {
            Ok(event) if event.need_rescan() || event.paths.iter().any(is_settings) => on_change(),
            Ok(_) => {}
            Err(error) => log::warn!("settings watcher: {error}"),
        };
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut source = RecommendedWatcher::new(report, config)?;
        source.watch(folder, RecursiveMode::NonRecursive)?;
        Ok(Watcher { _source: source })
    }

    fn folder(&self) -> &Path {
        self.location.parent().unwrap_or(Path::new("."))
    }

    /// Replaces the file in one step. A link to a file elsewhere stays a link.
    fn write(&self, stored: &Map<String, Value>) -> io::Result<()> {
        fs::create_dir_all(self.folder())?;
        let location = fs::canonicalize(&self.location).unwrap_or_else(|_| self.location.clone());
        let staged = location.with_extension("json.new");
        fs::write(&staged, serde_json::to_vec_pretty(stored)?)?;
        fs::rename(staged, location)
    }

    fn failed(&self, source: io::Error) -> Error {
        Error::Io {
            location: self.location.clone(),
            source,
        }
    }
}
