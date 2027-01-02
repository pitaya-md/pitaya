//! The page of the settings window that turns plugins on and off.

use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, div, prelude::FluentBuilder,
};
use language::{Text, tr};
use plugin_host::PluginId;
use plugin_vault::{InstalledPlugin, Unaccepted, list};
use settings::{Entry, Field, Page};
use settings_ui::{
    DeviceConfig, PageGroup, SettingsPage, SettingsPages, SettingsRow, SettingsSection,
    VaultConfig, active_vault, has_command, run_command,
};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, IconName, Switch, rems_from_px,
    show_alert,
};

use crate::{
    installed::{are_allowed, blocked_reason},
    plugins::{PluginState, Plugins},
};

const WARNING: Text = tr!(
    "Plugins are code that other people wrote, and Pitaya cannot promise what they do. Only turn \
     on plugins that you trust."
);

const OPEN_MARKETPLACE: &str = "marketplace.open";

struct PluginsPage {
    plugins: Option<WeakEntity<Plugins>>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn register(cx: &mut App) {
    let page = SettingsPage::for_vault(
        Page::Plugins.id(),
        Page::Plugins.label(),
        IconName::Puzzle,
        |config, _, cx| cx.new(|cx| PluginsPage::new(config, cx)),
    );
    let page = page.entries(entries).group(PageGroup::Extensions, 0);
    SettingsPages::register([page], cx);
}

fn entries(cx: &App) -> Vec<Entry> {
    let plugins = active_vault(cx).and_then(|config| Plugins::of_config(&config, cx));
    let installed = plugins.iter().flat_map(|plugins| {
        let installed = plugins.read(cx).installed().iter();
        installed.map(|plugin| Entry {
            id: row_id(&plugin.manifest.id).as_ref().into(),
            section: Field::CommunityPlugins.info().section.into(),
            label: plugin.manifest.name.as_str().into(),
            description: plugin.manifest.description.as_str().into(),
            keywords: vec!["plugin".into()],
        })
    });
    let own = Entry::from(Field::AllowCommunityPlugins);
    std::iter::once(own).chain(installed).collect()
}

fn row_id(id: &PluginId) -> SharedString {
    format!("plugins.installed.{id}").into()
}

fn question(title: String, message: String) -> Alert {
    Alert {
        title: title.into(),
        message: message.into(),
        buttons: vec![
            AlertButton {
                label: tr!("Turn On").into(),
                role: ButtonRole::Default,
            },
            AlertButton {
                label: tr!("Cancel").into(),
                role: ButtonRole::Cancel,
            },
        ],
    }
}

/// Runs `action` when the user agrees.
fn ask(alert: &Alert, action: impl FnOnce(&mut App) + 'static, window: &mut Window, cx: &mut App) {
    let answer = show_alert(alert, window, cx);
    cx.spawn(async move |cx| {
        if answer.await == Some(0) {
            cx.update(action);
        }
    })
    .detach();
}

pub(crate) fn allow(are_allowed: bool, cx: &mut App) {
    let settings = DeviceConfig::store(cx).clone();
    settings.update(cx, |settings, cx| {
        settings.update(
            move |settings| settings.plugins.allow_community = are_allowed,
            cx,
        );
    });
}

/// Asks about what the plugin gets, and turns it on or lets it do more when the user agrees.
pub fn ask_to_turn_on(
    plugins: &Entity<Plugins>,
    plugin: &InstalledPlugin,
    window: &mut Window,
    cx: &mut App,
) {
    let name = &plugin.manifest.name;
    let is_on = plugins.read(cx).is_on(&plugin.manifest.id);
    let unaccepted = plugins.read(cx).unaccepted(plugin).filter(|_| is_on);
    let (title, words) = match unaccepted {
        Some(Unaccepted::More(permissions)) => (
            tr!("Let {name} do more?"),
            tr!(
                "It now also asks for:{permissions}",
                permissions = list(permissions)
            ),
        ),
        _ => (tr!("Turn on {name}?"), plugin.permission_words()),
    };
    let alert = question(
        title,
        format!("{words}\n\n{}", tr!("Only turn on plugins that you trust.")),
    );
    let (plugins, id, accepted) = (
        plugins.clone(),
        plugin.manifest.id.clone(),
        plugin.permissions(),
    );
    let turn_on = move |cx: &mut App| {
        plugins.update(cx, |plugins, cx| plugins.turn_on(&id, accepted, cx));
    };
    ask(&alert, turn_on, window, cx);
}

impl PluginsPage {
    fn new(config: &Entity<VaultConfig>, cx: &mut Context<Self>) -> Self {
        let settings = DeviceConfig::store(cx).clone();
        let mut subscriptions = vec![cx.observe(&settings, |_, _, cx| cx.notify())];
        let plugins = Plugins::of_config(config, cx);
        if let Some(plugins) = &plugins {
            subscriptions.push(cx.observe(plugins, |_, _, cx| cx.notify()));
            plugins.update(cx, Plugins::look_for_plugins);
        }
        Self {
            plugins: plugins.map(|plugins| plugins.downgrade()),
            _subscriptions: subscriptions,
        }
    }

    fn restricted_mode(cx: &App) -> SettingsSection {
        let info = Field::AllowCommunityPlugins.info();
        let switch = Switch::new("allow-plugins", info.label, are_allowed(cx))
            .hide_label()
            .on_toggle(|is_on, window, cx| {
                if !is_on {
                    return allow(false, cx);
                }
                let message = format!(
                    "{WARNING} {}",
                    tr!("Each one stays off until you turn it on.")
                );
                let alert = question(tr!("Allow plugins from other people?").to_string(), message);
                ask(&alert, |cx| allow(true, cx), window, cx);
            });
        let row = SettingsRow::new(info.id, info.label).description(WARNING);
        SettingsSection::new(info.section).child(row.child(switch))
    }

    fn row(plugins: &Entity<Plugins>, plugin: &InstalledPlugin, cx: &App) -> SettingsRow {
        let (id, manifest) = (plugin.manifest.id.clone(), &plugin.manifest);
        let all = plugins.read(cx);
        let is_waiting = are_allowed(cx) && all.is_on(&id);
        let waiting = all.unaccepted(plugin).filter(|_| is_waiting);
        let blocked = blocked_reason(plugin, cx);
        let is_blocked = blocked.is_some();
        let (problem, remedy) = match (waiting, all.state(&id)) {
            _ if is_blocked => (blocked.map(|reason| tr!("It was blocked: {reason}")), None),
            (Some(Unaccepted::Everything), _) => {
                let problem = tr!("It starts after you agree to what it can do.").to_string();
                (Some(problem), Some(tr!("Review")))
            }
            (Some(Unaccepted::More(permissions)), _) => {
                let problem = tr!(
                    "It waits, because it now also asks for:{permissions}",
                    permissions = list(permissions)
                );
                (Some(problem), Some(tr!("Review")))
            }
            (None, Some(PluginState::Failed(reason))) => {
                (Some(tr!("It stopped: {reason}")), Some(tr!("Start Again")))
            }
            (None, _) => (None, None),
        };
        let remedy = remedy.map(|label| {
            let (plugins, plugin) = (plugins.clone(), plugin.clone());
            Button::new(format!("remedy-{id}"), label)
                .variant(ButtonVariant::Secondary)
                .on_click(move |_, window, cx| {
                    if plugins.read(cx).unaccepted(&plugin).is_some() {
                        ask_to_turn_on(&plugins, &plugin, window, cx);
                    } else {
                        let id = &plugin.manifest.id;
                        plugins.update(cx, |plugins, cx| plugins.start_installed(id, cx));
                    }
                })
        });
        let switch = Switch::new(
            format!("plugin-{id}"),
            manifest.name.clone(),
            all.is_on(&id),
        )
        .hide_label()
        .disabled(!are_allowed(cx) || (is_blocked && !all.is_on(&id)))
        .on_toggle({
            let (plugins, plugin) = (plugins.clone(), plugin.clone());
            move |is_on, window, cx| {
                if is_on {
                    ask_to_turn_on(&plugins, &plugin, window, cx);
                } else {
                    let id = &plugin.manifest.id;
                    plugins.update(cx, |plugins, cx| plugins.turn_off(id, cx));
                }
            }
        });
        let mut about = tr!("Version {version}", version = manifest.version);
        let author = manifest.author.split('<').next().unwrap_or_default().trim();
        if !author.is_empty() {
            about = tr!("{about} by {author}");
        }
        let row = SettingsRow::new(row_id(&id), manifest.name.clone())
            .icon(IconName::Puzzle)
            .tooltip(about);
        let row = if manifest.description.is_empty() {
            row
        } else {
            row.description(manifest.description.clone())
        };
        row.problem(problem).children(remedy).child(switch)
    }

    fn installed(&self, cx: &App) -> SettingsSection {
        let section = SettingsSection::new(Field::CommunityPlugins.info().section);
        let plugins = self.plugins.as_ref().and_then(WeakEntity::upgrade);
        let Some(plugins) = plugins else {
            return section;
        };
        let all = plugins.read(cx);
        let rows = all.installed().iter();
        let rows = rows.map(|plugin| Self::row(&plugins, plugin, cx));
        let broken = all.broken().iter().map(|broken| {
            let name = broken.folder.name().to_owned();
            SettingsRow::new(format!("plugins.broken.{}", broken.folder.as_str()), name)
                .problem(Some(broken.reason.clone()))
        });
        let rows: Vec<_> = rows.chain(broken).collect();
        let look_again = {
            let plugins = plugins.clone();
            Button::new("look-again", tr!("Look Again"))
                .variant(ButtonVariant::Secondary)
                .on_click(move |_, _, cx| plugins.update(cx, Plugins::look_for_plugins))
        };
        let count = rows.len();
        let count = match count {
            0 => tr!("This vault has no plugins").to_string(),
            _ => tr!(
                count,
                one: "{count} plugin in this vault",
                other: "{count} plugins in this vault",
            ),
        };
        let folders = SettingsRow::new("plugins.folders", count)
            .description(tr!(
                "Pitaya looks in the folders .pitaya/plugins and .obsidian/plugins."
            ))
            .child(look_again);
        section.children(rows).child(folders)
    }
}

impl Render for PluginsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .child(Self::restricted_mode(cx))
            .child(self.installed(cx))
            .when(has_command(OPEN_MARKETPLACE, cx), |page| {
                let open = Button::new("open-marketplace", tr!("Open Marketplace"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(|_, _, cx| run_command(OPEN_MARKETPLACE, cx));
                page.child(div().flex().child(open))
            })
    }
}
