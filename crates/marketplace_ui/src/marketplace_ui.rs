//! The tab that finds, installs, updates and removes plugins and themes, and
//! that adds templates which everyone can use.

mod detail;
mod page;
mod store;
mod templates;

use std::sync::Arc;

use gpui::{App, AppContext, Context, Global, Window};
use language::tr;
use marketplace::{EntryId, HttpWeb, Kind, Web};
use serde_json::Value;
use settings_ui::{BROWSE_THEMES, DeviceConfig, run_command};
use workspace::{
    AppLink, AppLinkKind, AppLinkKinds, Command, Commands, IdTaken, ItemKinds, Location, MenuName,
    Workspace,
};

pub use page::MarketplacePage;
use store::{Key, Marketplace};
use templates::TemplateLink;

language::translations!();

const OPEN: &str = "marketplace.open";

/// Where the marketplace reads from. It is the web, unless something is set before [`init`].
#[derive(Clone)]
pub struct MarketplaceWeb(pub Arc<dyn Web>);

impl Global for MarketplaceWeb {}

/// What a link leads to, until the page shows it.
#[derive(Clone, Default)]
pub(crate) enum Linked {
    #[default]
    Nothing,
    Kind(Kind),
    Entry(Key),
    Template(TemplateLink),
}

impl Global for Linked {}

/// Opens the page of a plugin or theme, as in `pitaya://marketplace/plugins/calendar`. Installing it
/// stays with the person.
fn open_link(link: &AppLink, cx: &mut App) -> bool {
    let (kind, id) = link.path().split_once('/').unwrap_or_default();
    let kind = match kind {
        "plugins" => Kind::Plugin,
        "themes" => Kind::Theme,
        _ => return false,
    };
    let Ok(id) = EntryId::parse(id) else {
        return false;
    };
    cx.set_global(Linked::Entry((kind, id)));
    run_command(OPEN, cx);
    true
}

/// Shows a template, as in `pitaya://t/{slug}?server={address}`. Adding it stays with the person.
fn open_template(link: &AppLink, cx: &mut App) -> bool {
    let Some(link) = TemplateLink::of(link, cx) else {
        return false;
    };
    cx.set_global(Linked::Template(link));
    run_command(OPEN, cx);
    true
}

fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let location = Location::new(MarketplacePage::ID, None, Value::Null);
    workspace.open(location, window, cx);
}

/// Adds the tab, and ends what a crash interrupted in every vault that opens.
/// Call it after `DeviceConfig::init`,
/// `plugin_ui::init`, `templates_ui::init`, `database_ui::init` and `sync_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    if !cx.has_global::<MarketplaceWeb>() {
        cx.set_global(MarketplaceWeb(Arc::new(HttpWeb::new())));
    }
    let web = cx.global::<MarketplaceWeb>().0.clone();
    let folder = DeviceConfig::folder(cx).join("marketplace");
    let store = cx.new(|cx| Marketplace::new(web, folder.into(), cx));
    ItemKinds::add(MarketplacePage::kind(store.clone()), cx)?;
    let browse_themes = Command::in_workspace(
        BROWSE_THEMES,
        tr!("Browse Themes"),
        |workspace, window, cx| {
            cx.set_global(Linked::Kind(Kind::Theme));
            open(workspace, window, cx);
        },
    );
    Commands::register(tr!("Appearance"), [browse_themes], cx)?;
    let open_command =
        Command::in_workspace(OPEN, tr!("Open Marketplace"), open).menu(MenuName::View, 1);
    Commands::register(tr!("App"), [open_command], cx)?;
    AppLinkKinds::add(AppLinkKind::new("marketplace", open_link), cx)?;
    AppLinkKinds::add(AppLinkKind::new("t", open_template), cx)?;
    cx.observe_new::<Workspace>(move |workspace, window, cx| {
        let vault = workspace.vault().clone();
        store.update(cx, |store, cx| store.clean_up(&vault, cx));
        let waits = !matches!(cx.try_global(), None | Some(Linked::Nothing));
        if let Some(window) = window.filter(|_| waits) {
            // The link came while no vault was open.
            cx.defer_in(window, open);
        }
    })
    .detach();
    Ok(())
}
