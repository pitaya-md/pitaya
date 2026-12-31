use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use futures::{StreamExt, channel::mpsc};
use gpui::{App, AppContext, Context, Entity, Global, SharedString, Task};
use settings::{DeviceFile, DeviceSettings, Error, Overrides, VaultFile, VaultSettings, Watcher};
use ui::ThemeAssets;
use vault::{Vault, VaultPath};

use crate::{InstalledTheme, SettingsStore, theme_assets::LoadedAssets};

/// Everything in the `.pitaya` folder of a vault that the settings window changes.
pub struct VaultConfig {
    pub settings: Entity<SettingsStore<VaultSettings>>,
    pub hotkeys: Entity<SettingsStore<Overrides>>,
    vault: Vault,
    themes: Vec<InstalledTheme>,
    /// Of the theme in use. While they are read, those of the last one.
    assets: LoadedAssets,
    reading_themes: Task<()>,
    reading_assets: Task<()>,
}

/// What a [`VaultConfig`] starts with, ready for the main thread.
pub struct LoadedConfig {
    settings: Result<VaultSettings, Error>,
    hotkeys: Result<Overrides, Error>,
    themes: Vec<InstalledTheme>,
}

impl LoadedConfig {
    /// Blocks, so call it from a background task.
    pub fn read(vault: &Vault) -> Self {
        Self {
            settings: VaultSettings::load(vault),
            hotkeys: Overrides::load(vault),
            themes: InstalledTheme::load_all(vault),
        }
    }

    /// `None` when the file is broken. The settings are the default ones then.
    pub fn settings(&self) -> Option<&VaultSettings> {
        self.settings.as_ref().ok()
    }
}

impl VaultConfig {
    pub fn new(vault: Vault, loaded: LoadedConfig, cx: &mut Context<Self>) -> Self {
        let source = Arc::new(vault.clone());
        let settings = cx.new(|cx| SettingsStore::new(source.clone(), loaded.settings, cx));
        let hotkeys = cx.new(|cx| SettingsStore::new(source, loaded.hotkeys, cx));
        cx.on_release(|this, cx| {
            let vault = this.vault.clone();
            cx.background_spawn(async move { drop(vault) }).detach();
        })
        .detach();
        cx.observe(&settings, |this, _, cx| this.read_assets(cx))
            .detach();
        let mut this = Self {
            settings,
            hotkeys,
            vault,
            themes: loaded.themes,
            assets: LoadedAssets::default(),
            reading_themes: Task::ready(()),
            reading_assets: Task::ready(()),
        };
        // They can take longer than all the rest, so the vault opens without them.
        this.read_assets(cx);
        this
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// The name of the folder of the vault.
    pub fn name(&self) -> SharedString {
        let name = self.vault.location().file_name();
        name.unwrap_or_default()
            .to_string_lossy()
            .into_owned()
            .into()
    }

    /// The community themes of the vault, by name. The entity notifies when they change.
    pub fn themes(&self) -> &[InstalledTheme] {
        &self.themes
    }

    /// The files that a theme brings for one of its variants. There are none until they are read, and
    /// the entity notifies then.
    pub fn theme_assets(&self, theme: &InstalledTheme, is_dark: bool) -> Arc<ThemeAssets> {
        match self.assets.theme == theme.manifest.name {
            true => Arc::clone(self.assets.get(is_dark)),
            false => Arc::default(),
        }
    }

    /// Call it with the paths of every `VaultEvent::ConfigChanged` of the vault.
    pub fn files_changed(&mut self, paths: &[VaultPath], cx: &mut Context<Self>) {
        if VaultSettings::is_among(paths) {
            self.settings.update(cx, SettingsStore::reload);
        }
        if Overrides::is_among(paths) {
            self.hotkeys.update(cx, SettingsStore::reload);
        }
        if InstalledTheme::are_among(paths) {
            self.read_themes(cx);
        }
    }

    fn read_themes(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let theme = self.theme_in_use(cx);
        self.reading_themes = cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move {
                let themes = InstalledTheme::load_all(&vault);
                let assets = LoadedAssets::load(theme, &themes, &vault);
                (themes, assets)
            });
            let (themes, assets) = read.await;
            this.update(cx, |this, cx| {
                if this.themes != themes || this.assets != assets {
                    this.themes = themes;
                    this.assets = assets;
                    this.read_assets(cx);
                    cx.notify();
                }
            })
            .ok();
        });
    }

    fn theme_in_use(&self, cx: &App) -> Arc<str> {
        Arc::clone(&self.settings.read(cx).get().appearance.theme)
    }

    /// Reads the files of the theme in use, unless they are those that are there.
    fn read_assets(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme_in_use(cx);
        if theme == self.assets.theme {
            return;
        }
        let (themes, vault) = (self.themes.clone(), self.vault.clone());
        self.reading_assets = cx.spawn(async move |this, cx| {
            let read =
                cx.background_spawn(async move { LoadedAssets::load(theme, &themes, &vault) });
            let assets = read.await;
            this.update(cx, |this, cx| {
                if assets.theme == this.theme_in_use(cx) {
                    this.assets = assets;
                    cx.notify();
                }
            })
            .ok();
        });
    }
}

/// The settings of this computer, which every window shares.
pub struct DeviceConfig {
    folder: PathBuf,
    store: Entity<SettingsStore<DeviceSettings>>,
    _watcher: Option<Watcher>,
    _changes: Task<()>,
}

impl Global for DeviceConfig {}

impl DeviceConfig {
    /// Reads the settings from the folder where the app keeps its own files, and follows them. This
    /// reads one small file on the main thread, because the first window already needs it.
    pub fn init(folder: &Path, cx: &mut App) {
        let file = DeviceFile::in_folder(folder);
        let loaded = file.load();
        let (sender, mut changes) = mpsc::unbounded();
        let watcher = file.watch(move || {
            // The receiver is gone only when the app quits.
            sender.unbounded_send(()).ok();
        });
        let watcher = watcher.inspect_err(|error| log::warn!("{error}")).ok();
        let store = cx.new(|cx| SettingsStore::new(Arc::new(file), loaded, cx));
        let weak = store.downgrade();
        let follow = cx.spawn(async move |cx| {
            while changes.next().await.is_some() {
                if weak.update(cx, SettingsStore::reload).is_err() {
                    break;
                }
            }
        });
        cx.set_global(Self {
            folder: folder.to_owned(),
            store,
            _watcher: watcher,
            _changes: follow,
        });
    }

    /// Where the app keeps its own files.
    pub fn folder(cx: &App) -> &Path {
        &cx.global::<Self>().folder
    }

    pub fn store(cx: &App) -> &Entity<SettingsStore<DeviceSettings>> {
        &cx.global::<Self>().store
    }

    pub fn get(cx: &App) -> &DeviceSettings {
        Self::store(cx).read(cx).get()
    }
}
