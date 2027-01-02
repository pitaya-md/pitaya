//! The types of callouts that plugins declare.

use std::sync::Arc;

use css::ColorScheme;
use gpui::{App, AppContext, Context, Entity, Subscription, Window};
use plugin_looks::{DeclaredCallout, callout_types};
use theme::{CalloutTypes, Theme};
use ui::ThemeContext;
use workspace::{OpenVault, ShownNote};

use crate::plugins::Plugins;

/// The types that the plugins of a vault declare, with their colors in an exported note, which
/// always has the light theme.
pub fn exported_callouts(vault: &Entity<OpenVault>, cx: &mut App) -> CalloutTypes {
    let plugins = Plugins::of(vault, cx);
    let theme = Theme::builtin(ColorScheme::Light);
    callout_types(&plugins.read(cx).declared_callouts(), theme)
}

/// Shows the types in a note.
pub(crate) struct PluginCallouts {
    note: ShownNote,
    plugins: Entity<Plugins>,
    declared: Vec<DeclaredCallout>,
    _subscriptions: [Subscription; 2],
}

impl PluginCallouts {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        cx.new(|cx| {
            let subscriptions = [
                cx.observe(&plugins, |this: &mut Self, _, cx| {
                    let declared = this.plugins.read(cx).declared_callouts();
                    if declared != this.declared {
                        this.declared = declared;
                        this.show(cx);
                    }
                }),
                ui::observe_theme(cx, Self::show),
            ];
            let declared = plugins.read(cx).declared_callouts();
            let mut this = Self {
                note,
                plugins,
                declared,
                _subscriptions: subscriptions,
            };
            this.show(cx);
            this
        })
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let types = Arc::new(callout_types(&self.declared, cx.theme().source()));
        self.note
            .preview
            .update(cx, |preview, cx| preview.set_callout_types(types, cx));
    }
}
