use std::{io::Cursor, sync::Arc};

use futures::lock::Mutex;
use gpui::{
    AppContext, Context, Entity, EntityId, Image, ImageFormat, SharedString, Task, WeakEntity,
};
use marketplace::{Catalog, Details, Entry, EntryId, Kind, Package, Web, clean_up, uninstall};
use picture_limits::{PictureLimits, measure};
use plugin_host::PluginId;
use plugin_ui::Plugins;
use rustc_hash::FxHashMap;
use settings::AppearanceSettings;
use settings_ui::VaultConfig;
use url::Url;
use vault::VaultPath;
use workspace::OpenVault;

const MAX_PICTURE: u64 = 16 * 1024 * 1024;

pub(crate) enum Loaded<T> {
    Loading,
    Ready(T),
    Failed(SharedString),
}

impl<T> Loaded<T> {
    pub(crate) fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Loading | Self::Failed(_) => None,
        }
    }
}

pub(crate) type Key = (Kind, EntryId);

pub(crate) fn key(entry: &Entry) -> Key {
    (entry.kind, entry.id.clone())
}

/// What a person installed in one vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    pub version: SharedString,
    pub folder: VaultPath,
}

/// A vault that things are installed in. Weak, so that a page does not keep the vault open.
#[derive(Clone)]
pub(crate) struct Place {
    config: WeakEntity<VaultConfig>,
    plugins: WeakEntity<Plugins>,
}

impl Place {
    pub(crate) fn new(config: &Entity<VaultConfig>, plugins: &Entity<Plugins>) -> Self {
        Self {
            config: config.downgrade(),
            plugins: plugins.downgrade(),
        }
    }

    pub(crate) fn config(&self) -> Option<Entity<VaultConfig>> {
        self.config.upgrade()
    }

    pub(crate) fn plugins(&self) -> Option<Entity<Plugins>> {
        self.plugins.upgrade()
    }

    fn id(&self) -> EntityId {
        self.plugins.entity_id()
    }

    /// Everything of a kind that is installed here, whether or not the registry has it.
    pub(crate) fn entries(&self, kind: Kind, cx: &gpui::App) -> Vec<Entry> {
        let entry = |id: &str, name: &str, author: &str| {
            let id = EntryId::parse(id).ok()?;
            Some(Entry::installed(kind, id, name.into(), author.into()))
        };
        match kind {
            Kind::Plugin => {
                let own = kind.folder();
                let plugins = self.plugins();
                let plugins = plugins.iter().flat_map(|it| it.read(cx).installed());
                let plugins = plugins.filter(|plugin| plugin.folder.is_within(&own));
                let manifests = plugins.map(|plugin| &plugin.manifest);
                manifests
                    .filter_map(|it| {
                        let description = it.description.clone();
                        let entry = entry(it.id.as_str(), &it.name, &it.author)?;
                        Some(Entry {
                            description,
                            ..entry
                        })
                    })
                    .collect()
            }
            Kind::Theme => {
                let config = self.config();
                let themes = config.iter().flat_map(|it| it.read(cx).themes());
                let manifests = themes.map(|theme| &theme.manifest);
                manifests
                    .filter_map(|it| entry(&it.id, &it.display_name, &it.author))
                    .collect()
            }
        }
    }

    pub(crate) fn installed(&self, kind: Kind, id: &EntryId, cx: &gpui::App) -> Option<Installed> {
        match kind {
            Kind::Plugin => {
                let plugins = self.plugins()?;
                let mut plugins = plugins.read(cx).installed().iter();
                let own = Kind::Plugin.folder();
                let plugin = plugins.find(|plugin| {
                    plugin.manifest.id.as_str() == id.as_str() && plugin.folder.is_within(&own)
                })?;
                Some(Installed {
                    version: plugin.manifest.version.clone().into(),
                    folder: plugin.folder.clone(),
                })
            }
            Kind::Theme => {
                let config = self.config()?;
                let mut themes = config.read(cx).themes().iter();
                let theme = themes.find(|theme| *theme.manifest.id == *id.as_str())?;
                Some(Installed {
                    version: theme.manifest.version.to_string().into(),
                    folder: theme.folder.clone(),
                })
            }
        }
    }
}

impl Place {
    pub(crate) fn uses_theme(&self, entry: &Entry, cx: &gpui::App) -> bool {
        let Some(config) = self.config() else {
            return false;
        };
        let config = config.read(cx);
        let mut themes = config.themes().iter();
        let theme = themes.find(|theme| *theme.manifest.id == *entry.id.as_str());
        let used = &config.settings.read(cx).get().appearance.theme;
        theme.is_some_and(|theme| theme.manifest.name == *used)
    }
}

/// The marketplace, for every window and vault of the app. Its work goes on when the page closes.
pub(crate) struct Marketplace {
    web: Arc<dyn Web>,
    pub catalog: Loaded<Arc<Catalog>>,
    pub is_refreshing: bool,
    refreshing: Task<()>,
    details: FxHashMap<Key, Loaded<Details>>,
    readmes: FxHashMap<Key, Loaded<Option<SharedString>>>,
    pictures: FxHashMap<Url, Loaded<Arc<Image>>>,
    working: Vec<(EntityId, Key)>,
    problems: FxHashMap<(EntityId, Key), SharedString>,
    /// Held while the files of a vault change.
    turn: Arc<Mutex<()>>,
}

impl Marketplace {
    pub(crate) fn new(web: Arc<dyn Web>) -> Self {
        Self {
            web,
            catalog: Loaded::Loading,
            is_refreshing: false,
            refreshing: Task::ready(()),
            details: FxHashMap::default(),
            readmes: FxHashMap::default(),
            pictures: FxHashMap::default(),
            working: Vec::new(),
            problems: FxHashMap::default(),
            turn: Arc::default(),
        }
    }

    /// Reads the registry again. What is there stays until the answer comes.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.is_refreshing = true;
        if self.catalog.ready().is_none() {
            self.catalog = Loaded::Loading;
        }
        cx.notify();
        let web = self.web.clone();
        self.refreshing = cx.spawn(async move |this, cx| {
            let catalog = cx
                .background_spawn(async move { Catalog::fetch(&*web) })
                .await;
            this.update(cx, |this, cx| {
                this.is_refreshing = false;
                this.catalog = match catalog {
                    Ok(catalog) => {
                        this.details.clear();
                        this.readmes.clear();
                        this.pictures.retain(|_, picture| picture.ready().is_some());
                        Loaded::Ready(Arc::new(catalog))
                    }
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                cx.notify();
            })
            .ok();
        });
    }

    pub(crate) fn details(&self, key: &Key) -> Option<&Loaded<Details>> {
        self.details.get(key)
    }

    pub(crate) fn readme(&self, key: &Key) -> Option<&Loaded<Option<SharedString>>> {
        self.readmes.get(key)
    }

    pub(crate) fn picture(&self, address: &Url) -> Option<&Loaded<Arc<Image>>> {
        self.pictures.get(address)
    }

    /// Reads what the page of an entry shows, unless it is there already.
    pub(crate) fn look_into(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some(repository) = entry.repository.clone() else {
            return;
        };
        let key = key(entry);
        if !self.details.contains_key(&key) {
            self.details.insert(key.clone(), Loaded::Loading);
            let (web, entry, key) = (self.web.clone(), entry.clone(), key.clone());
            let read = cx.background_spawn(async move { Details::fetch(&*web, &entry) });
            cx.spawn(async move |this, cx| {
                let read = loaded(read.await);
                this.update(cx, |this, cx| {
                    this.details.insert(key, read);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        if !self.readmes.contains_key(&key) {
            self.readmes.insert(key.clone(), Loaded::Loading);
            let web = self.web.clone();
            let read = cx.background_spawn(async move {
                let readme = marketplace::fetch_readme(&*web, &repository)?;
                Ok::<_, marketplace::WebError>(readme.map(SharedString::from))
            });
            cx.spawn(async move |this, cx| {
                let read = loaded(read.await);
                this.update(cx, |this, cx| {
                    this.readmes.insert(key, read);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        for address in &entry.screenshots {
            self.load_picture(address, cx);
        }
    }

    fn load_picture(&mut self, address: &Url, cx: &mut Context<Self>) {
        if self.pictures.contains_key(address) {
            return;
        }
        self.pictures.insert(address.clone(), Loaded::Loading);
        let (web, address) = (self.web.clone(), address.clone());
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn({
                let address = address.clone();
                async move {
                    let bytes = web
                        .get(&address, MAX_PICTURE)
                        .map_err(|it| it.to_string())?;
                    let format = format_of(&bytes).ok_or("this kind of picture is not known")?;
                    measure(Cursor::new(&bytes), PictureLimits::FROM_THE_WEB)
                        .map_err(|it| it.to_string())?;
                    Ok::<_, String>(Arc::new(Image::from_bytes(format, bytes)))
                }
            });
            let read = loaded(read.await);
            this.update(cx, |this, cx| {
                this.pictures.insert(address, read);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn is_working(&self, place: &Place, entry: &Entry) -> bool {
        let job = (place.id(), key(entry));
        self.working.contains(&job)
    }

    /// Why the last change of an entry did not work.
    pub(crate) fn problem(&self, place: &Place, entry: &Entry) -> Option<&SharedString> {
        self.problems.get(&(place.id(), key(entry)))
    }

    /// Installs the last release of an entry, or updates to it.
    pub(crate) fn install(&mut self, place: &Place, entry: &Entry, cx: &mut Context<Self>) {
        let Some(catalog) = self.catalog.ready().cloned() else {
            return;
        };
        let installed = place.installed(entry.kind, &entry.id, cx);
        let (web, entry_read) = (self.web.clone(), entry.clone());
        let package = cx.background_spawn(async move {
            Package::fetch(&*web, &entry_read, &catalog).map_err(|error| error.to_string())
        });
        let place_of_work = place.clone();
        let entry_changed = entry.clone();
        self.work(place, entry, cx, async move |cx| {
            let package = package.await?;
            let folder = match installed {
                Some(installed) => installed.folder,
                None => {
                    let folder = package.id.folder(package.kind);
                    folder.map_err(|error| error.to_string())?
                }
            };
            place_of_work
                .change(&entry_changed, cx, move |vault| {
                    package
                        .install(vault, &folder)
                        .map_err(|error| error.to_string())
                })
                .await
        });
    }

    /// Deletes an entry, and what a plugin kept on this device.
    pub(crate) fn uninstall(&mut self, place: &Place, entry: &Entry, cx: &mut Context<Self>) {
        let Some(installed) = place.installed(entry.kind, &entry.id, cx) else {
            return;
        };
        let place_of_work = place.clone();
        let removed = entry.clone();
        self.work(place, entry, cx, async move |cx| {
            let theme = place_of_work.theme_name(&removed, cx);
            place_of_work
                .change(&removed, cx, move |vault| {
                    uninstall(vault, &installed.folder).map_err(|error| error.to_string())
                })
                .await?;
            match removed.kind {
                Kind::Plugin => place_of_work.forget_plugin(&removed, cx).await,
                Kind::Theme => {
                    place_of_work.stop_using(theme, cx);
                    Ok(())
                }
            }
        });
    }

    /// Runs `work` when nothing else changes files, and keeps what went wrong.
    fn work(
        &mut self,
        place: &Place,
        entry: &Entry,
        cx: &mut Context<Self>,
        work: impl AsyncFnOnce(&mut gpui::AsyncApp) -> Result<(), String> + 'static,
    ) {
        let job = (place.id(), key(entry));
        if self.working.contains(&job) {
            return;
        }
        self.working.push(job.clone());
        self.problems.remove(&job);
        cx.notify();
        let turn = self.turn.clone();
        cx.spawn(async move |this, cx| {
            let done = {
                let _turn = turn.lock().await;
                work(cx).await
            };
            this.update(cx, |this, cx| {
                this.working.retain(|working| *working != job);
                if let Err(problem) = done {
                    log::warn!("{} of the marketplace: {problem}", job.1.1);
                    this.problems.insert(job, problem.into());
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn clean_up(&mut self, vault: &Entity<OpenVault>, cx: &mut Context<Self>) {
        let plugins = Plugins::of(vault, cx);
        let place = Place::new(vault.read(cx).config(), &plugins);
        let files = plugins.read(cx).vault_files().clone();
        let turn = self.turn.clone();
        cx.spawn(async move |_, cx| {
            let _turn = turn.lock().await;
            let cleaned = cx.background_spawn(async move { clean_up(&files) }).await;
            match cleaned {
                Ok(true) => place.look_again(cx),
                Ok(false) => {}
                Err(error) => log::warn!("an interrupted installation is still there: {error}"),
            }
        })
        .detach();
    }
}

impl Place {
    async fn change(
        &self,
        entry: &Entry,
        cx: &mut gpui::AsyncApp,
        change: impl FnOnce(&vault::Vault) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let plugins = self.plugins().ok_or("the vault was closed")?;
        match entry.kind {
            Kind::Plugin => {
                let id = plugin_id(entry)?;
                let changed =
                    plugins.update(cx, |plugins, cx| plugins.change_files(&id, change, cx));
                changed.await
            }
            Kind::Theme => {
                let files = plugins.read_with(cx, |plugins, _| plugins.vault_files().clone());
                let changed = cx.background_spawn(async move { change(&files) }).await;
                self.look_again(cx);
                changed
            }
        }
    }

    /// The vault tells nobody about the changes in its own folder that the app makes itself.
    fn look_again(&self, cx: &mut gpui::AsyncApp) {
        if let Some(plugins) = self.plugins() {
            plugins.update(cx, Plugins::look_for_plugins);
        }
        if let Some(config) = self.config() {
            config.update(cx, |config, cx| {
                config.files_changed(&[Kind::Theme.folder()], cx);
            });
        }
    }

    async fn forget_plugin(&self, entry: &Entry, cx: &mut gpui::AsyncApp) -> Result<(), String> {
        let plugins = self.plugins().ok_or("the vault was closed")?;
        let id = plugin_id(entry)?;
        let forgotten = plugins.update(cx, |plugins, cx| {
            plugins.turn_off(&id, cx);
            plugins.look_for_plugins(cx);
            plugins.forget(&id, cx)
        });
        forgotten.await.map_err(|error| error.to_string())
    }

    fn theme_name(&self, entry: &Entry, cx: &gpui::AsyncApp) -> Option<Arc<str>> {
        self.config()?.read_with(cx, |config, _| {
            let mut themes = config.themes().iter();
            let theme = themes.find(|theme| *theme.manifest.id == *entry.id.as_str())?;
            Some(theme.manifest.name.clone())
        })
    }

    fn stop_using(&self, theme: Option<Arc<str>>, cx: &mut gpui::AsyncApp) {
        let (Some(config), Some(theme)) = (self.config(), theme) else {
            return;
        };
        let settings = config.read_with(cx, |config, _| config.settings.clone());
        settings.update(cx, |settings, cx| {
            settings.update(
                move |settings| {
                    if settings.appearance.theme == theme {
                        settings.appearance.theme = AppearanceSettings::default().theme;
                    }
                },
                cx,
            );
        });
    }
}

fn plugin_id(entry: &Entry) -> Result<PluginId, String> {
    PluginId::parse(entry.id.as_str()).map_err(|error| error.to_string())
}

fn loaded<T, E: ToString>(result: Result<T, E>) -> Loaded<T> {
    match result {
        Ok(value) => Loaded::Ready(value),
        Err(error) => Loaded::Failed(error.to_string().into()),
    }
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [0xff, 0xd8, 0xff, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', b'8', ..] => Some(ImageFormat::Gif),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some(ImageFormat::Webp),
        _ => None,
    }
}
