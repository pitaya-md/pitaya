use std::collections::HashSet;

use gpui::{App, AppContext, AsyncApp, Entity};
use language::tr;
use obsidian::{ObsidianPlugin, PLUGIN_FOLDER, Trial};
use plugin_ui::{PluginId, PluginOffer, PluginOffers, Plugins};
use vault::{Vault, VaultPath};
use workspace::OpenVault;

/// Where a plugin with the same id can be already.
const PLUGIN_FOLDERS: [&str; 2] = [".pitaya/plugins", PLUGIN_FOLDER];

/// What happened to the plugins of Obsidian.
#[derive(Default)]
pub(super) struct Added {
    pub count: usize,
    /// The names of those that the vault had. Neither their files nor their settings changed.
    pub kept: Vec<String>,
    pub problems: Vec<String>,
    /// Turns on what was on in Obsidian. Nothing runs before the user agrees.
    pub offers: Option<Entity<PluginOffers>>,
}

/// Brings plugins into the vault, turned off. Without `copies_files` they are in its folder already.
pub(super) async fn add(
    plugins: Vec<ObsidianPlugin>,
    copies_files: bool,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncApp,
) -> Added {
    let mut added = Added::default();
    let (plugins, twins) = split_twins(plugins);
    let plugins = if copies_files {
        cx.update(|cx| forget_removed(&plugins, vault, cx));
        let files = vault.read_with(cx, |vault, _| vault.vault().clone());
        let copied = cx.background_spawn(async move { copy_all(&files, plugins) });
        let (new, rest) = copied.await;
        added = rest;
        added.count = new.len();
        new
    } else {
        plugins
    };
    added.problems.extend(twins.iter().map(|plugin| {
        let name = &plugin.name;
        tr!("Plugin {name}: another one in Obsidian has the same id")
    }));
    added.offers = cx.update(|cx| offers(plugins, vault, cx));
    added
}

/// Obsidian can have a plugin twice, in folders with different names. The first one counts.
fn split_twins(plugins: Vec<ObsidianPlugin>) -> (Vec<ObsidianPlugin>, Vec<ObsidianPlugin>) {
    let mut ids = HashSet::new();
    plugins
        .into_iter()
        .partition(|plugin| ids.insert(plugin.id.to_ascii_lowercase()))
}

/// A plugin that was on here and whose files are gone would start as soon as they are back.
fn forget_removed(plugins: &[ObsidianPlugin], vault: &Entity<OpenVault>, cx: &mut App) {
    let ids = plugins.iter();
    let ids = ids.filter_map(|plugin| PluginId::parse(&plugin.id).ok());
    Plugins::of(vault, cx).update(cx, |all, cx| {
        for id in ids {
            let files = all.vault_files();
            let mut installed = all.installed().iter();
            let is_there = installed.any(|plugin| {
                plugin.manifest.id == id && files.location_of(&plugin.folder).is_dir()
            });
            if all.is_on(&id) && !is_there {
                all.turn_off(&id, cx);
            }
        }
    });
}

fn copy_all(vault: &Vault, plugins: Vec<ObsidianPlugin>) -> (Vec<ObsidianPlugin>, Added) {
    let (mut new, mut added) = (Vec::new(), Added::default());
    for plugin in plugins {
        let has_place = |parent: &str| {
            let folder = VaultPath::parse(&format!("{parent}/{}", plugin.id));
            folder.is_ok_and(|folder| vault.location_of(&folder).symlink_metadata().is_ok())
        };
        if PLUGIN_FOLDERS.into_iter().any(has_place) {
            added.kept.push(plugin.name);
            continue;
        }
        match copy(vault, &plugin) {
            Ok(()) => new.push(plugin),
            Err(error) => {
                let problem = tr!("Plugin {name}: {error:#}", name = plugin.name);
                added.problems.push(problem);
            }
        }
    }
    (new, added)
}

fn copy(vault: &Vault, plugin: &ObsidianPlugin) -> anyhow::Result<()> {
    let folder = VaultPath::parse(PLUGIN_FOLDER)?.resolve(&plugin.id)?;
    vault.import_folder(&folder, |target| Ok(plugin.copy_to(target)?))
}

fn offers(
    plugins: Vec<ObsidianPlugin>,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> Option<Entity<PluginOffers>> {
    let all = Plugins::of(vault, cx);
    let offers: Vec<_> = plugins
        .into_iter()
        .filter(|plugin| plugin.was_on)
        .filter_map(|plugin| {
            let id = PluginId::parse(&plugin.id).ok()?;
            let is_on = all.read(cx).is_on(&id);
            (!is_on).then(|| offer(id, &plugin))
        })
        .collect();
    (!offers.is_empty()).then(|| cx.new(|cx| PluginOffers::new(all, offers, cx)))
}

fn offer(id: PluginId, plugin: &ObsidianPlugin) -> PluginOffer {
    let version = &plugin.version;
    let (note, is_chosen) = match plugin.trial() {
        _ if !plugin.has_code() => (Some(tr!("Its file main.js is missing").to_string()), false),
        Trial::Starts => (None, true),
        Trial::DoesNotStart => {
            let note = tr!("Version {version} does not start in Pitaya yet");
            (Some(note), false)
        }
        Trial::NotTried => {
            let note = tr!("Version {version} was not tried in Pitaya");
            (Some(note), true)
        }
    };
    PluginOffer {
        id,
        name: plugin.name.clone().into(),
        note: note.map(Into::into),
        is_chosen,
    }
}
