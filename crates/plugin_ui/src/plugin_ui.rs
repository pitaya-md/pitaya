//! Runs the plugins of an open vault in the desktop app and shows what they draw.

mod app_host;
mod blocks;
mod callouts;
mod contributions;
mod exported;
mod files;
mod folds;
mod installed;
mod leaves;
mod marks;
mod menu;
mod modal;
mod notifications;
mod offers;
mod page;
mod plugin_settings;
mod plugin_status;
mod plugin_view;
mod plugins;
mod property_types;
mod resources;
mod rewrites;
mod run_widget;
mod secrets;
mod settings_page;
mod shown_text;
mod storage;
mod suggestions;
mod texts;
mod web;
mod wording;

use callouts::PluginCallouts;
use folds::PluginFolds;
use gpui::{App, AppContext};
use page::{PageLayer, PagePlace};
use texts::PluginTexts;
use workspace::{
    Commands, FileMenuExtensions, IdTaken, NoteExtension, NoteExtensions, TabMenuExtensions,
    WindowLayer, WindowLayers, Workspace,
};

pub use blocks::PluginBlocks;
pub use callouts::exported_callouts;
pub use exported::{Exported, code_languages, exported};
pub use installed::{
    BlockedPlugins, BrokenPlugin, InstalledPlugin, are_allowed, blocked_reason,
    words as permission_words,
};
pub use offers::{PluginOffer, PluginOffers};
pub use plugin_host::PluginId;
pub use plugin_view::PluginView;
pub use plugins::{PluginPackage, PluginState, Plugins};
pub use secrets::SecretKeeper;
pub use settings_page::ask_to_turn_on;
pub use texts::{ShownPart, ShownRun, shown_texts};

/// Runs the plugins that are turned on in every vault that opens, and adds their page to the
/// settings. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    if !cx.has_global::<SecretKeeper>() {
        cx.set_global(SecretKeeper::of_the_system());
    }
    settings_page::register(cx);
    let unavailable = |workspace: &Workspace, cx: &mut App| {
        let plugins = Plugins::of(workspace.vault(), cx);
        plugins.read(cx).unavailable_commands(cx)
    };
    Commands::ask_for_unavailable(unavailable, cx);
    notifications::init(cx);
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let this = cx.entity();
        let plugins = Plugins::of(workspace.vault(), cx);
        plugins.update(cx, |plugins, cx| plugins.set_workspace(&this, window, cx));
    })
    .detach();
    FileMenuExtensions::add(menu::file_menu(), cx)?;
    TabMenuExtensions::add(menu::tab_menu(), cx)?;
    let pages = WindowLayer::new("plugins", |vault, window, cx| {
        let plugins = Plugins::of(vault, cx);
        cx.new(|cx| PageLayer::new(&plugins, PagePlace::Workspace, window, cx))
    });
    WindowLayers::add(pages, cx)?;
    NoteExtensions::add(NoteExtension::new("plugins", PluginBlocks::attach), cx)?;
    NoteExtensions::add(NoteExtension::new("plugin-texts", PluginTexts::attach), cx)?;
    let callouts = NoteExtension::new("plugin-callouts", PluginCallouts::attach);
    NoteExtensions::add(callouts, cx)?;
    NoteExtensions::add(NoteExtension::new("plugin-folds", PluginFolds::attach), cx)
}
