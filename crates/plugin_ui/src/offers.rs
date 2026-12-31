//! Plugins that came into a vault together, and one question for all of them.

use std::collections::HashSet;

use gpui::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use plugin_host::{Permissions, PluginId};
use ui::{Label, LabelSize, Switch, ThemeContext, Tone, rems_from_px};

use crate::{
    installed::are_allowed,
    plugins::{PluginState, Plugins},
    settings_page::allow,
};

const WARNING: &str = "Plugins are code written by other people, and Pitaya did not review it. A \
                       plugin that is on could read, change and delete everything in this vault, \
                       use the network and the clipboard, and open other apps. Only turn on \
                       plugins that you trust.";
const NOT_ALLOWED_YET: &str = "This also allows plugins from other people on this device.";

pub struct PluginOffer {
    pub id: PluginId,
    pub name: SharedString,
    /// What to know before turning it on.
    pub note: Option<SharedString>,
    pub is_chosen: bool,
}

/// Lets the user turn on several plugins at once. They stay off until then. The buttons are up to
/// the dialog around it.
pub struct PluginOffers {
    plugins: Entity<Plugins>,
    offers: Vec<PluginOffer>,
    /// Which ones were turned on, once the user agreed.
    turned_on: Option<HashSet<PluginId>>,
    _changes: Subscription,
}

impl PluginOffers {
    pub fn new(plugins: Entity<Plugins>, offers: Vec<PluginOffer>, cx: &mut Context<Self>) -> Self {
        plugins.update(cx, Plugins::look_for_plugins);
        Self {
            _changes: cx.observe(&plugins, |_, _, cx| cx.notify()),
            plugins,
            offers,
            turned_on: None,
        }
    }

    /// Whether the user still has to choose.
    pub fn is_open(&self) -> bool {
        self.turned_on.is_none()
    }

    /// The chosen plugins that are in the vault, which are those that can be turned on.
    fn chosen(&self, cx: &App) -> Vec<(PluginId, Permissions)> {
        let plugins = self.plugins.read(cx).installed().iter();
        let plugins = plugins.filter(|plugin| {
            let mut offers = self.offers.iter();
            offers.any(|offer| offer.is_chosen && offer.id == plugin.manifest.id)
        });
        plugins
            .map(|plugin| (plugin.manifest.id.clone(), plugin.permissions()))
            .collect()
    }

    /// How many plugins [`turn_on`](Self::turn_on) turns on.
    pub fn chosen_count(&self, cx: &App) -> usize {
        self.chosen(cx).len()
    }

    /// Gives the chosen plugins what [`PluginOffers`] says that they get. Call it only when the
    /// user asks for it with that in view.
    pub fn turn_on(&mut self, cx: &mut Context<Self>) {
        let chosen = self.chosen(cx);
        self.plugins.update(cx, |plugins, cx| {
            for (id, permissions) in &chosen {
                plugins.turn_on(id, *permissions, cx);
            }
        });
        if !are_allowed(cx) {
            allow(true, cx);
        }
        self.turned_on = Some(chosen.into_iter().map(|(id, _)| id).collect());
        cx.notify();
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let offer = &self.offers[index];
        let is_there = {
            let mut installed = self.plugins.read(cx).installed().iter();
            installed.any(|plugin| plugin.manifest.id == offer.id)
        };
        let note = offer.note.clone();
        let switch = Switch::new(
            format!("offer-{}", offer.id),
            offer.name.clone(),
            offer.is_chosen && is_there,
        )
        .hide_label()
        .disabled(!is_there)
        .on_toggle({
            let this = cx.weak_entity();
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.offers[index].is_chosen = is_on;
                    cx.notify();
                })
                .ok();
            }
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(rems_from_px(12.))
            .child(
                div()
                    .min_w_0()
                    .child(Label::new(offer.name.clone()))
                    .children(
                        note.map(|note| Label::new(note).size(LabelSize::Small).tone(Tone::Muted)),
                    ),
            )
            .child(switch)
    }

    fn question(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().colors.text_muted;
        let mut warning = WARNING.to_owned();
        if !are_allowed(cx) {
            warning = format!("{warning} {NOT_ALLOWED_YET}");
        }
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(10.))
            .child(div().text_color(muted).child(warning))
            .child(
                div()
                    .id("offers")
                    .max_h(rems_from_px(240.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .children((0..self.offers.len()).map(|index| self.row(index, cx))),
            )
    }

    fn answer(
        &self,
        turned_on: &HashSet<PluginId>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let plugins = self.plugins.read(cx);
        let chosen = self
            .offers
            .iter()
            .filter(|offer| turned_on.contains(&offer.id));
        let failed: Vec<_> = chosen
            .filter_map(|offer| match plugins.state(&offer.id) {
                Some(PluginState::Failed(reason)) => {
                    Some(format!("{} did not start: {reason}", offer.name))
                }
                _ => None,
            })
            .collect();
        let count = turned_on.len() - failed.len();
        let text = match count {
            1 => "1 plugin is on.".to_owned(),
            _ => format!("{count} plugins are on."),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(format!(
                "{text} The Plugins page of the settings turns them off."
            ))
            .child(
                div()
                    .id("failed")
                    .max_h(rems_from_px(160.))
                    .overflow_y_scroll()
                    .text_color(cx.theme().colors.error_text)
                    .children(failed),
            )
    }
}

impl Render for PluginOffers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.turned_on {
            None => self.question(cx).into_any_element(),
            Some(turned_on) => self.answer(turned_on, cx).into_any_element(),
        }
    }
}
