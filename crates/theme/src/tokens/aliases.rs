use css::Color;

use super::{Component, Semantic, Status, token_groups};

pub(crate) struct AliasSources<'a> {
    pub(crate) semantic: &'a Semantic,
    pub(crate) status: &'a Status,
    pub(crate) component: &'a Component,
}

macro_rules! aliases {
    ($($alias:ident $variable:literal follows $target:literal $($path:ident).+;)*) => {
        token_groups! {
            Aliases {
                $($alias: Color = $variable,)*
            }
        }

        /// Each alias with the variable it takes its value from unless a theme sets it.
        pub(crate) const FOLLOWS: &[(&str, &str)] = &[$(($variable, $target),)*];

        impl From<AliasSources<'_>> for Aliases {
            fn from(sources: AliasSources<'_>) -> Self {
                Self {
                    $($alias: sources.$($path).+,)*
                }
            }
        }
    };
}

aliases! {
    brand "--brand" follows "--accent" semantic.accent.default;
    brand_hover "--brand-hover" follows "--accent-hover" semantic.accent.hover;
    brand_active "--brand-active" follows "--accent-active" semantic.accent.active;
    brand_subtle "--brand-subtle" follows "--accent-subtle" semantic.accent.subtle;
    brand_border "--brand-border" follows "--accent-border" semantic.accent.border;
    brand_text "--brand-text" follows "--accent-text" semantic.accent.text;
    background "--background" follows "--bg-primary" semantic.bg.primary;
    foreground "--foreground" follows "--text-primary" semantic.text.primary;
    card "--card" follows "--bg-elevated" semantic.bg.elevated;
    card_foreground "--card-foreground" follows "--text-primary" semantic.text.primary;
    popover "--popover" follows "--menu-bg" component.menu_bg;
    popover_foreground "--popover-foreground" follows "--text-primary" semantic.text.primary;
    primary "--primary" follows "--accent" semantic.accent.default;
    primary_foreground "--primary-foreground" follows "--text-on-accent" semantic.text.on_accent;
    secondary "--secondary" follows "--bg-secondary" semantic.bg.secondary;
    secondary_foreground "--secondary-foreground" follows "--text-primary" semantic.text.primary;
    muted "--muted" follows "--bg-tertiary" semantic.bg.tertiary;
    muted_foreground "--muted-foreground" follows "--text-muted" semantic.text.muted;
    destructive "--destructive" follows "--status-error" status.error;
    destructive_foreground "--destructive-foreground" follows "--status-error-on-solid" status.error_on_solid;
    input "--input" follows "--input-border" component.input_border;
    ring "--ring" follows "--border-focus" semantic.border.focus;
    chart_1 "--chart-1" follows "--accent" semantic.accent.default;
    chart_2 "--chart-2" follows "--syntax-string" semantic.syntax.string;
    chart_3 "--chart-3" follows "--syntax-function" semantic.syntax.function;
    chart_4 "--chart-4" follows "--status-warning" status.warning;
    chart_5 "--chart-5" follows "--status-error" status.error;
    graph_text "--graph-text" follows "--text-secondary" semantic.text.secondary;
    graph_line "--graph-line" follows "--border-strong" semantic.border.strong;
    graph_node "--graph-node" follows "--text-muted" semantic.text.muted;
    graph_node_unresolved "--graph-node-unresolved" follows "--text-disabled" semantic.text.disabled;
    graph_node_focused "--graph-node-focused" follows "--accent" semantic.accent.default;
    graph_node_tag "--graph-node-tag" follows "--status-success" status.success;
    graph_node_attachment "--graph-node-attachment" follows "--status-warning" status.warning;
    sidebar "--sidebar" follows "--sidebar-bg" component.sidebar_bg;
    sidebar_foreground "--sidebar-foreground" follows "--text-primary" semantic.text.primary;
    sidebar_primary "--sidebar-primary" follows "--accent" semantic.accent.default;
    sidebar_primary_foreground "--sidebar-primary-foreground" follows "--text-on-accent" semantic.text.on_accent;
    sidebar_accent "--sidebar-accent" follows "--accent-subtle" semantic.accent.subtle;
    sidebar_accent_foreground "--sidebar-accent-foreground" follows "--accent-text" semantic.accent.text;
    sidebar_ring "--sidebar-ring" follows "--border-focus" semantic.border.focus;
}
