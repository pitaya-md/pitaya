use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, relative,
};
use language::{Text, tr};
use markdown_ui::ReadingText;
use marketplace::{Catalog, Entry, Kind, is_newer};
use plugin_ui::{InstalledPlugin, Plugins, are_allowed, ask_to_turn_on, blocked_reason};
use settings_ui::{Disclosure, SettingsRow, SettingsSection, open_settings};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, IconName, Label, MenuItem, Popover,
    Spinner, ThemeContext, Tone, rems_from_px, show_alert,
};

use crate::{
    page::MarketplacePage,
    store::{Installed, Loaded, Marketplace, Place, key},
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn installed_plugin(
    place: &Place,
    entry: &Entry,
    cx: &App,
) -> Option<(Entity<Plugins>, InstalledPlugin)> {
    let plugins = place.plugins()?;
    let mut installed = plugins.read(cx).installed().iter();
    let plugin = installed.find(|plugin| plugin.manifest.id.as_str() == entry.id.as_str());
    let plugin = plugin?.clone();
    Some((plugins, plugin))
}

fn confirm_uninstall(
    store: &Entity<Marketplace>,
    place: &Place,
    entry: &Entry,
    window: &mut Window,
    cx: &mut App,
) {
    let message = match entry.kind {
        Kind::Plugin => {
            tr!(
                "Its settings and everything that it stored for this vault are deleted too. You \
                 cannot undo this."
            )
        }
        Kind::Theme => tr!("Its files are deleted. You cannot undo this."),
    };
    let alert = Alert {
        title: tr!("Uninstall {name}?", name = entry.name).into(),
        message: message.into(),
        buttons: vec![
            AlertButton {
                label: tr!("Uninstall").into(),
                role: ButtonRole::Destructive,
            },
            AlertButton {
                label: tr!("Cancel").into(),
                role: ButtonRole::Cancel,
            },
        ],
    };
    let answer = show_alert(&alert, window, cx);
    let (store, place, entry) = (store.clone(), place.clone(), entry.clone());
    cx.spawn(async move |cx| {
        if answer.await == Some(0) {
            store.update(cx, |store, cx| store.uninstall(&place, &entry, cx));
        }
    })
    .detach();
}

/// What a theme or plugin that is installed can do next, besides an update.
fn use_button(place: &Place, entry: &Entry, cx: &App) -> Option<Button> {
    match entry.kind {
        Kind::Plugin => {
            let (plugins, plugin) = installed_plugin(place, entry, cx)?;
            let is_on = plugins.read(cx).is_on(&plugin.manifest.id);
            let may_run = are_allowed(cx) && blocked_reason(&plugin, cx).is_none();
            (!is_on && may_run).then(|| {
                Button::new("marketplace-turn-on", tr!("Turn On…")).on_click(
                    move |_, window, cx| {
                        ask_to_turn_on(&plugins, &plugin, window, cx);
                    },
                )
            })
        }
        Kind::Theme => {
            let config = place.config()?;
            let config = config.read(cx);
            let mut themes = config.themes().iter();
            let theme = themes.find(|theme| *theme.manifest.id == *entry.id.as_str())?;
            let name = theme.manifest.name.clone();
            let settings = config.settings.clone();
            let is_used = settings.read(cx).get().appearance.theme == name;
            let label = if is_used {
                tr!("In Use")
            } else {
                tr!("Use Theme")
            };
            let button = Button::new("marketplace-use", label).disabled(is_used);
            Some(button.on_click(move |_, _, cx| {
                let name = name.clone();
                settings.update(cx, |settings, cx| {
                    settings.update(move |all| all.appearance.theme = name.clone(), cx);
                });
            }))
        }
    }
}

impl MarketplacePage {
    pub(crate) fn render_detail(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let installed = self
            .place
            .as_ref()
            .and_then(|place| place.installed(entry.kind, &entry.id, cx));
        let catalog = self.store.read(cx).catalog.ready().cloned();
        let catalog = catalog.unwrap_or_default();
        let notices = self.notices(entry, installed.as_ref(), &catalog, cx);
        let mut about = Vec::new();
        if !entry.author.is_empty() {
            about.push(entry.author.clone());
        }
        if entry.listing.is_none() && self.store.read(cx).catalog.ready().is_some() {
            about.push(tr!("Not in the marketplace").to_string());
        }
        let header = detail_header(
            entry.name.clone(),
            about.join(" · "),
            entry.description.clone(),
            self.actions(entry, installed.as_ref(), &catalog, cx),
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .child(header)
            .children(notices)
            .children(self.render_readme(entry, window, cx))
            .children(self.render_permissions(entry, cx))
            .child(self.render_source(entry, installed.as_ref(), cx))
    }

    fn actions(
        &self,
        entry: &Entry,
        installed: Option<&Installed>,
        catalog: &Catalog,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(place) = &self.place else {
            return Vec::new();
        };
        if self.store.read(cx).is_working(place, entry) {
            return vec![Spinner::new("marketplace-working", tr!("Working")).into_any_element()];
        }
        let may_install =
            catalog.check_listed(entry).is_ok() && (entry.kind == Kind::Theme || are_allowed(cx));
        let install = |label: SharedString| {
            let (store, place, entry) = (self.store.clone(), place.clone(), entry.clone());
            Button::new("marketplace-install", label)
                .disabled(!may_install)
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| store.install(&place, &entry, cx));
                })
                .into_any_element()
        };
        let more = self.more_menu(entry, installed.is_some(), place);
        let Some(installed) = installed else {
            return vec![install(tr!("Install").into()), more];
        };
        let mut actions = Vec::new();
        match catalog.update(entry, &installed.version) {
            Some(version) => actions.push(install(tr!("Update to {version}").into())),
            None => {
                actions.extend(use_button(place, entry, cx).map(IntoElement::into_any_element));
            }
        }
        actions.push(more);
        actions
    }

    fn more_menu(&self, entry: &Entry, is_installed: bool, place: &Place) -> AnyElement {
        let source = entry.listing.as_ref();
        let source = source.map(|listing| listing.repository.page());
        let button = Button::icon_only(
            "marketplace-more",
            IconName::MoreHorizontal,
            tr!("More for {name}", name = entry.name),
        );
        let (store, place, entry) = (self.store.clone(), place.clone(), entry.clone());
        let menu = Popover::menu(button, move |menu, _, _| {
            let menu = match source.clone() {
                Some(source) => {
                    let open = move |_: &mut Window, cx: &mut App| cx.open_url(&source);
                    menu.item(MenuItem::new(tr!("Show Source"), open).icon(IconName::ExternalLink))
                }
                None => menu,
            };
            if !is_installed {
                return menu;
            }
            let (store, place, entry) = (store.clone(), place.clone(), entry.clone());
            let uninstall = move |window: &mut Window, cx: &mut App| {
                confirm_uninstall(&store, &place, &entry, window, cx);
            };
            let menu = if source.is_some() {
                menu.separator()
            } else {
                menu
            };
            menu.item(
                MenuItem::new(tr!("Uninstall"), uninstall)
                    .icon(IconName::Trash)
                    .destructive(),
            )
        });
        menu.into_any_element()
    }

    /// What a person should know before they install or keep it.
    fn notices(
        &self,
        entry: &Entry,
        installed: Option<&Installed>,
        catalog: &Catalog,
        cx: &Context<Self>,
    ) -> Option<SettingsSection> {
        let store = self.store.read(cx);
        let mut rows = Vec::new();
        let notice = |id: &'static str, title: String, problem: String| {
            SettingsRow::new(id, title).problem(Some(problem))
        };
        let problem = self.place.as_ref();
        if let Some(problem) = problem.and_then(|place| store.problem(place, entry)) {
            let title = tr!("That did not work").to_string();
            rows.push(notice("marketplace.failed", title, problem.to_string()));
        }
        if entry.kind == Kind::Plugin && !are_allowed(cx) {
            let row = SettingsRow::new(
                "marketplace.restricted",
                tr!("Plugins from other people are off"),
            )
            .description(tr!(
                "Allow them in the settings of plugins before you install one."
            ))
            .child(
                Button::new("marketplace-allow", tr!("Open Plugins"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(|_, _, cx| {
                        cx.defer(|cx| {
                            open_settings(Some(settings::Page::Plugins.id()), cx);
                        });
                    }),
            );
            rows.push(row);
        }
        let refused = match installed {
            Some(installed) => catalog.check(entry, &installed.version),
            None => catalog.check_listed(entry),
        };
        let gone = entry
            .listing
            .as_ref()
            .filter(|listing| !listing.is_available);
        if let Err(refusal) = refused {
            let title = tr!("Not available").to_string();
            rows.push(notice("marketplace.blocked", title, refusal.to_string()));
        } else {
            rows.extend(catalog.blocked(entry).filter_map(|blocked| {
                let versions = blocked.versions.as_ref()?.join(", ");
                let title = tr!("Taken back: {versions}");
                let id = format!("marketplace.blocked.{versions}");
                Some(SettingsRow::new(id, title).problem(Some(blocked.reason.clone())))
            }));
            if gone.is_some() {
                let row = SettingsRow::new("marketplace.gone", tr!("Its author took it down"));
                rows.push(row.description(tr!("It keeps working here, without updates.")));
            }
        }
        let needed = entry.listing.as_ref().map(|listing| &listing.requires);
        if let Some(needed) = needed.filter(|needed| is_newer(needed, APP_VERSION)) {
            let title = tr!("It may not work in this version of Pitaya").to_string();
            let problem = tr!("It asks for Pitaya {needed}, and this is {APP_VERSION}.");
            rows.push(notice("marketplace.version", title, problem));
        }
        (!rows.is_empty()).then(|| SettingsSection::untitled().children(rows))
    }

    fn render_readme(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let text = match self.store.read(cx).readme(&key(entry))? {
            Loaded::Loading => {
                let spinner = Spinner::new("marketplace-readme", tr!("Loading the description"));
                return Some(spinner.into_any_element());
            }
            Loaded::Ready(text) => text.clone()?,
            Loaded::Failed(problem) => {
                let problem = tr!("The description did not load: {problem}");
                return Some(Label::new(problem).tone(Tone::Muted).into_any_element());
            }
        };
        let shown = self.readme.as_ref();
        let readme = match shown.filter(|readme| *readme.read(cx).text() == text) {
            Some(readme) => readme.clone(),
            None => {
                let readme = cx.new(|cx| ReadingText::new(text, window, cx));
                self.readme.insert(readme).clone()
            }
        };
        Some(readme.into_any_element())
    }

    fn render_source(
        &self,
        entry: &Entry,
        installed: Option<&Installed>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_shown = self.shows_source;
        let rows = is_shown.then(|| self.source_rows(entry, installed));
        let this = cx.weak_entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.shows_source = !this.shows_source;
                cx.notify();
            })
            .ok();
        };
        Disclosure::new(
            "marketplace-source",
            tr!("Version and source"),
            is_shown,
            toggle,
        )
        .children(rows.map(|rows| SettingsSection::untitled().children(rows)))
    }

    fn source_rows(&self, entry: &Entry, installed: Option<&Installed>) -> Vec<SettingsRow> {
        let value = |text: String| Label::new(text).tone(Tone::Secondary);
        let row = |id: &'static str, label: Text, text: String| {
            SettingsRow::new(id, label).child(value(text))
        };
        let mut rows = Vec::new();
        if let Some(installed) = installed {
            let version = installed.version.to_string();
            rows.push(row(
                "marketplace.installed",
                tr!("Installed version"),
                version,
            ));
        }
        let Some(listing) = &entry.listing else {
            return rows;
        };
        let version = listing.version.clone();
        rows.push(row("marketplace.latest", tr!("Latest version"), version));
        let needed = listing.requires.clone();
        rows.push(row("marketplace.needs", tr!("Needs Pitaya"), needed));
        let count = listing.downloads;
        let downloads = tr!(count, one: "{count} download", other: "{count} downloads");
        rows.push(row("marketplace.downloads", tr!("Downloads"), downloads));
        let source = listing.repository.page();
        let open = {
            let source = source.clone();
            move |_: &mut Window, cx: &mut App| cx.open_url(&source)
        };
        rows.push(
            SettingsRow::new("marketplace.links", tr!("Source"))
                .description(source)
                .on_open(open),
        );
        rows
    }

    /// Says what a plugin asks for, in one sentence.
    fn render_permissions(
        &self,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if entry.kind == Kind::Theme {
            return None;
        }
        let words = entry.listing.as_ref()?.permissions.iter();
        let words = words.map(|permission| lowercase_start(permission.words().as_str()));
        let words: Vec<_> = words.collect();
        let sentence = match words.split_last() {
            None => tr!("This plugin asks for no permissions.").to_string(),
            Some((last, [])) => tr!("This plugin asks to {last}. {WHEN_ASKED}"),
            Some((last, others)) => {
                let others = others.join(", ");
                tr!("This plugin asks to {others} and {last}. {WHEN_ASKED}")
            }
        };
        let color = cx.theme().colors.text_secondary;
        Some(div().text_color(color).child(sentence))
    }
}

const WHEN_ASKED: Text = tr!("You decide when you turn it on, and only for this vault.");

fn lowercase_start(words: &str) -> String {
    let mut letters = words.chars();
    let start = letters.next().into_iter().flat_map(char::to_lowercase);
    start.chain(letters).collect()
}

/// The name of something in the marketplace, who made it, and what the person can do with it.
pub(crate) fn detail_header(
    name: String,
    about: String,
    description: String,
    actions: Vec<AnyElement>,
    cx: &App,
) -> impl IntoElement + use<> {
    let title = div()
        .flex_1()
        .min_w(rems_from_px(200.))
        .child(
            div()
                .id("marketplace-name")
                .text_size(rems_from_px(26.))
                .line_height(relative(1.25))
                .font_weight(FontWeight::MEDIUM)
                .role(Role::Heading)
                .child(name),
        )
        .child(Label::new(about).tone(Tone::Secondary));
    let actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rems_from_px(8.))
        .pt(rems_from_px(4.))
        .children(actions);
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(rems_from_px(8.))
                .child(title)
                .child(actions),
        )
        .children((!description.is_empty()).then(|| {
            div()
                .text_color(cx.theme().colors.text_secondary)
                .child(description)
        }))
}
