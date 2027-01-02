//! What a person sees of new versions: the updates in the settings, an item in the status bar
//! once there is something to decide, and a command. The crate `updates` does the work.

mod page;
mod release_notes;
mod status_item;
mod unavailable;
mod updater;

use std::{env, sync::Arc};

use gpui::{App, AppContext, Context, Window, actions};
use language::{Text, tr};
use settings::{Entry, Field, Page};
use settings_ui::{
    DeviceConfig, PagePart, PartPlace, SettingsPage, SettingsPages, active_vault, open_settings,
};
use ui::{IconName, Toast, ToastKind};
use updates::{HttpWeb, Installation, Source, Update, Updates};
use workspace::{Command, Commands, IdTaken, ItemKinds, Workspace};

use page::{Shows, UpdatesPage};
use release_notes::ReleaseNotes;
use unavailable::Unavailable;
pub use updater::{State, Updater};

language::translations!();

actions!(
    updates_ui,
    [
        /// Looks for a new version and shows what it finds.
        CheckForUpdates,
    ]
);

const SECTION: Text = tr!("Updates");
const PAGE: &str = "updates";
const STATUS_ROW: &str = "updates.status";

/// Looks for new versions, if this build says where they come from: `PITAYA_UPDATES_REPOSITORY` is
/// the repository on GitHub as `owner/name`, and `PITAYA_UPDATES_KEY` the public key that signs
/// them. Call it after `workspace::init` and `DeviceConfig::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    let repository = option_env!("PITAYA_UPDATES_REPOSITORY");
    let key = option_env!("PITAYA_UPDATES_KEY");
    let (Some(repository), Some(key)) = (repository, key) else {
        say_unavailable(cx);
        return Ok(());
    };
    let current = env!("CARGO_PKG_VERSION").parse();
    match (Source::new(repository, key), current) {
        (Ok(source), Ok(current)) => {
            let folder = DeviceConfig::folder(cx).to_owned();
            let installation = Installation::of_this_app();
            let web = Arc::new(HttpWeb::new());
            follow(
                Updates::new(source, web, installation, &folder, current),
                cx,
            )
        }
        (Err(error), _) => {
            log::error!("this build cannot be updated: {error}");
            say_unavailable(cx);
            Ok(())
        }
        (_, Err(error)) => {
            log::error!("this build cannot be updated: {error}");
            say_unavailable(cx);
            Ok(())
        }
    }
}

/// [`init`] with a source of the caller.
pub fn follow(updates: Updates, cx: &mut App) -> Result<(), IdTaken> {
    let command = Command::new(
        "app.check-updates",
        tr!("Check for Updates…"),
        CheckForUpdates,
    );
    Commands::register(tr!("App"), [command], cx)?;
    status_item::register(cx)?;
    ItemKinds::add(ReleaseNotes::kind(), cx)?;
    Updater::start(updates, cx);
    cx.on_action(|_: &CheckForUpdates, cx| {
        Updater::of(cx).update(cx, Updater::check);
        cx.defer(show_page);
    });
    let page = SettingsPage::new(PAGE, SECTION, IconName::History, |window, cx| {
        cx.new(|cx| UpdatesPage::new(Shows::All, window, cx))
    });
    let entries = |_: &App| {
        vec![Entry {
            id: STATUS_ROW.into(),
            section: SECTION.into(),
            label: tr!("Check for updates").into(),
            description: tr!("Looks for a new version of Pitaya.").into(),
            keywords: ["version", "release", "what's new", "changelog", "restart"]
                .map(Into::into)
                .into(),
        }]
    };
    SettingsPages::register([page.entries(entries).without_vault()], cx);
    let section = Field::CheckForUpdates.info().section;
    PagePart::new(Page::General, PartPlace::Rows(section), |_, window, cx| {
        cx.new(|cx| UpdatesPage::new(Shows::State, window, cx))
    })
    .entries(entries)
    .add(cx);
    PagePart::new(Page::General, PartPlace::End, |_, window, cx| {
        cx.new(|cx| UpdatesPage::new(Shows::News, window, cx))
    })
    .add(cx);
    follow_windows(cx);
    Ok(())
}

/// For a build that says nowhere where new versions come from. The settings show its version, and that
/// it stays as it is.
pub fn say_unavailable(cx: &mut App) {
    let entries = |_: &App| {
        vec![Entry {
            id: STATUS_ROW.into(),
            section: SECTION.into(),
            label: tr!("Version").into(),
            description: unavailable::REASON.into(),
            keywords: ["update", "release", "check for updates"]
                .map(Into::into)
                .into(),
        }]
    };
    let page = SettingsPage::new(PAGE, SECTION, IconName::History, |_, cx| {
        cx.new(|_| Unavailable { is_page: true })
    });
    SettingsPages::register([page.entries(entries).without_vault()], cx);
    PagePart::new(Page::General, PartPlace::End, |_, _, cx| {
        cx.new(|_| Unavailable { is_page: false })
    })
    .entries(entries)
    .add(cx);
}

fn show_page(cx: &mut App) {
    let page = match active_vault(cx) {
        Some(_) => Page::General.id(),
        None => PAGE,
    };
    open_settings(Some(page), cx);
}

/// Tells the person what the updater has to say, in one window with a vault.
fn follow_windows(cx: &mut App) {
    cx.observe_new::<Workspace>(|_, window, cx| {
        let Some(window) = window else {
            return;
        };
        let updater = Updater::of(cx);
        cx.observe_in(&updater, window, |workspace, _, window, cx| {
            announce(workspace, window, cx);
            offer(workspace, window, cx);
        })
        .detach();
        cx.observe_window_activation(window, offer).detach();
        cx.defer_in(window, announce);
    })
    .detach();
}

/// Offers a new version once, in the window that the person uses. The status bar and the settings
/// lead to it after that.
fn offer(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let updater = Updater::of(cx);
    if !window.is_window_active() || !updater.update(cx, Updater::take_offer) {
        return;
    }
    let toast = |update: &Update| {
        let title = tr!("Pitaya {version} is available", version = update.version);
        Toast::new(ToastKind::Info, title).until_dismissed()
    };
    let toast = match updater.read(cx).state() {
        State::Ready(update, _) => {
            let toast = toast(update).description(tr!("It is downloaded and ready."));
            let updater = updater.clone();
            toast.action(tr!("Install and Restart"), move |_, cx| {
                updater.update(cx, Updater::restart);
            })
        }
        State::Available(update, obstacle) => {
            let page = update.page.to_string();
            let toast = toast(update).description(format!("{obstacle}."));
            toast.action(tr!("Open Download Page"), move |_, cx| cx.open_url(&page))
        }
        _ => return,
    };
    workspace.show_toast(toast, cx);
}

/// Shows once what is new in this version, when it came as an update.
fn announce(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let updater = Updater::of(cx);
    if !updater.update(cx, Updater::take_first_start) {
        return;
    }
    let updater = updater.read(cx);
    if updater.own_notes().is_some() {
        workspace.open(ReleaseNotes::location(), window, cx);
        return;
    }
    let title = tr!("Pitaya is now {version}", version = updater.current());
    workspace.show_toast(Toast::new(ToastKind::Success, title), cx);
}
