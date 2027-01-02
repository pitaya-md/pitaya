//! Every component in one window, over the system's sidebar material.
//!
//! `cargo run -p ui --example gallery [directory of a community theme]...`

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, anyhow};
use css::{ColorScheme, Environment};
use gpui::{
    App, AppContext, Bounds, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TaskExt as _, TitlebarOptions, Toggled,
    Window, WindowBounds, WindowOptions, actions, div, point, prelude::FluentBuilder, px, size,
};
use native_ui::{Backdrop, BackdropStyle};
use theme::{Manifest, Theme};
use ui::{
    Alert, AlertButton, Align, Button, ButtonRole, ButtonVariant, Checkbox, ContextMenu,
    ControlSize, Icon, IconName, KeybindingHint, Label, LabelSize, ListRow, MenuItem, ModalKind,
    ModalLayer, Popover, Scrollbar, Separator, Switch, Tab, TabBar, ThemeContext, Toast, ToastKind,
    ToastLayer, Tone, Tooltip, Tree, TreeEvent, TreeIcon, TreeNode, show_alert,
};

actions!(gallery, [NewNote, Rename, ToggleSidebar]);

const NEW_NOTE_KEYS: &str = if cfg!(target_os = "macos") {
    "cmd-n"
} else {
    "ctrl-n"
};
const TOGGLE_SIDEBAR_KEYS: &str = if cfg!(target_os = "macos") {
    "cmd-\\"
} else {
    "ctrl-\\"
};

const NOTES: &[(&str, usize, bool)] = &[
    ("Journal", 0, true),
    ("2026-12-23", 1, false),
    ("2026-12-24", 1, false),
    ("Projects", 0, true),
    ("Pitaya", 1, true),
    ("Architecture", 2, false),
    ("Themes and hooks", 2, false),
    ("Garden", 1, false),
    ("Reading list", 0, false),
    ("Recipes", 0, true),
    ("Caldo verde", 1, false),
    ("Feijoada", 1, false),
];

struct Gallery {
    themes: Vec<Arc<Theme>>,
    backdrop: Entity<Backdrop>,
    tree: Entity<Tree>,
    collapsed: HashSet<SharedString>,
    modals: Entity<ModalLayer>,
    toasts: Entity<ToastLayer>,
    tabs: Vec<SharedString>,
    active_tab: usize,
    is_sidebar_shown: bool,
    is_wide: bool,
    has_line_numbers: bool,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 1],
}

impl Gallery {
    fn new(themes: Vec<Arc<Theme>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let style = backdrop_style(cx);
        let tree = cx.new(|cx| Tree::new("Notes", cx));
        let subscription = cx.subscribe(&tree, |this, tree, event, cx| match event {
            TreeEvent::Open { id, .. } => this.open(id.clone(), cx),
            TreeEvent::Toggle { id, is_expanded } => {
                if *is_expanded {
                    this.collapsed.remove(id);
                } else {
                    this.collapsed.insert(id.clone());
                }
                let nodes = nodes(&this.collapsed);
                tree.update(cx, |tree, cx| tree.set_nodes(nodes, cx));
            }
            TreeEvent::Move { .. } => {}
        });
        let mut this = Self {
            themes,
            backdrop: cx.new(|cx| Backdrop::new(style, window, cx)),
            tree,
            collapsed: HashSet::new(),
            modals: cx.new(|_| ModalLayer::new()),
            toasts: cx.new(|_| ToastLayer::new()),
            tabs: vec!["Architecture".into(), "Garden".into()],
            active_tab: 0,
            is_sidebar_shown: true,
            is_wide: true,
            has_line_numbers: false,
            scroll: ScrollHandle::new(),
            _subscriptions: [subscription],
        };
        let nodes = nodes(&this.collapsed);
        this.tree.update(cx, |tree, cx| tree.set_nodes(nodes, cx));
        this.show_active_note(cx);
        this
    }

    fn open(&mut self, note: SharedString, cx: &mut Context<Self>) {
        let open = self.tabs.iter().position(|tab| *tab == note);
        self.active_tab = open.unwrap_or_else(|| {
            self.tabs.push(note);
            self.tabs.len() - 1
        });
        self.show_active_note(cx);
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tabs.remove(index);
        if index < self.active_tab || self.active_tab == self.tabs.len() {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
        self.show_active_note(cx);
    }

    fn show_active_note(&mut self, cx: &mut Context<Self>) {
        let active = self.tabs.get(self.active_tab).cloned();
        self.tree.update(cx, |tree, cx| tree.set_active(active, cx));
        cx.notify();
    }

    fn toast(&self, toast: Toast, cx: &mut App) {
        self.toasts.update(cx, |toasts, cx| {
            toasts.show(toast, cx);
        });
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let tree = self.tree.clone();
        let gallery = cx.weak_entity();
        let notes = ContextMenu::new("notes", move |menu, _, cx| {
            let Some(name) = tree.read(cx).cursor().map(|node| node.label.clone()) else {
                return menu.item(MenuItem::action("New note", Box::new(NewNote)));
            };
            let gallery = gallery.clone();
            menu.heading(name.clone())
                .item(MenuItem::action("New note", Box::new(NewNote)).icon(IconName::FilePlus))
                .item(MenuItem::action("Rename…", Box::new(Rename)).icon(IconName::Pencil))
                .item(
                    MenuItem::new("Copy link", |_, _| {})
                        .icon(IconName::Link)
                        .disabled(true),
                )
                .separator()
                .item(
                    MenuItem::new("Move to trash", move |_, cx| {
                        let toast =
                            Toast::new(ToastKind::Success, format!("{name} is in the trash"))
                                .action("Undo", |_, _| {});
                        gallery.update(cx, |this, cx| this.toast(toast, cx)).ok();
                    })
                    .icon(IconName::Trash)
                    .destructive(),
                )
        })
        .flex_1()
        .min_h_0()
        .child(self.tree.clone());
        div()
            .relative()
            .flex_none()
            .w(px(250.0))
            .h_full()
            .border_r_1()
            .border_color(theme.colors.sidebar_border)
            .child(div().absolute().inset_0().child(self.backdrop.clone()))
            .child(
                div()
                    .occlude()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .pb(px(8.0))
                    .child(
                        div().flex().items_center().justify_end().h(px(44.0)).child(
                            Button::icon_only("new-note", IconName::FilePlus, "New note")
                                .action(Box::new(NewNote)),
                        ),
                    )
                    .child(notes),
            )
    }

    fn theme_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let themes = self.themes.clone();
        let current = cx.theme().source().display_name.clone();
        Popover::menu(
            Button::new("theme", current.to_string())
                .variant(ButtonVariant::Outline)
                .size(ControlSize::Mini)
                .icon(IconName::ChevronDown),
            move |menu, _, cx| {
                let current = cx.theme().source().name.clone();
                themes.iter().fold(menu.heading("Theme"), |menu, theme| {
                    let choice = theme.clone();
                    menu.item(
                        MenuItem::new(theme.display_name.to_string(), move |_, cx| {
                            ui::set_theme(choice.clone(), cx);
                        })
                        .checked(theme.name == current),
                    )
                })
            },
        )
        .align(Align::End)
    }

    fn tab_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let end = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .pr(px(8.0))
            .child(self.theme_menu(cx))
            .child(
                Button::icon_only("sidebar", IconName::PanelLeft, "Show the sidebar")
                    .pressed(self.is_sidebar_shown)
                    .action(Box::new(ToggleSidebar)),
            );
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            Tab::new(tab.clone(), tab.clone())
                .icon(IconName::FileText)
                .modified(index == 1)
        });
        TabBar::new("tabs", "Open notes")
            .tabs(tabs)
            .active(self.active_tab)
            .on_select(handler(cx, |this, index, _, cx| {
                this.active_tab = index;
                this.show_active_note(cx);
            }))
            .on_close(handler(cx, |this, index, _, cx| this.close_tab(index, cx)))
            .end(end)
    }

    fn components(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let buttons = [
            ("Default", ButtonVariant::Default),
            ("Secondary", ButtonVariant::Secondary),
            ("Outline", ButtonVariant::Outline),
            ("Ghost", ButtonVariant::Ghost),
            ("Destructive", ButtonVariant::Destructive),
        ]
        .map(|(name, variant)| {
            Button::new(name, name)
                .variant(variant)
                .size(ControlSize::Small)
        });
        let sizes = [
            ("Extra small", ControlSize::Mini),
            ("Small", ControlSize::Small),
            ("Medium", ControlSize::Regular),
            ("Large", ControlSize::Large),
        ]
        .map(|(name, size)| {
            Button::new(name, name)
                .icon(IconName::Plus)
                .variant(ButtonVariant::Secondary)
                .size(size)
        });
        let hint = KeybindingHint::for_action(&NewNote, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .p(px(28.0))
            .child(
                section("Buttons", cx).children(buttons).child(
                    Button::new("disabled", "Disabled")
                        .size(ControlSize::Small)
                        .disabled(true),
                ),
            )
            .child(section("Sizes", cx).children(sizes))
            .child(section("Icons", cx).children(IconName::ALL.iter().map(|icon| Icon::new(*icon))))
            .child(
                section("Labels", cx)
                    .child(Label::new("Large").size(LabelSize::Large))
                    .child(Label::new("Default"))
                    .child(Label::new("Muted").tone(Tone::Muted))
                    .child(Label::new("Accent").tone(Tone::Accent))
                    .child(Label::new("Success").tone(Tone::Success))
                    .child(Label::new("Warning").tone(Tone::Warning))
                    .child(Label::new("Error").tone(Tone::Error))
                    .child(Separator::vertical())
                    .children(hint),
            )
            .child(self.toggles(cx))
            .child(self.popups(cx))
            .child(section("List", cx).child(self.list(cx)))
    }

    fn toggles(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_partial = if self.has_line_numbers {
            Toggled::True
        } else {
            Toggled::Mixed
        };
        section("Toggles", cx)
            .child(
                Switch::new("wide", "Wide notes", self.is_wide)
                    .on_toggle(handler(cx, |this, is_on, _, _| this.is_wide = is_on)),
            )
            .child(Switch::new("locked", "Locked", true).disabled(true))
            .child(
                Checkbox::new("numbers", "Line numbers", self.has_line_numbers)
                    .on_toggle(handler(cx, |this, is_on, _, _| {
                        this.has_line_numbers = is_on
                    })),
            )
            .child(Checkbox::new("all", "All of them", is_partial))
    }

    fn popups(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let secondary = |id: &'static str, label: &'static str| {
            Button::new(id, label)
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Small)
        };
        let open_dialog = |id, label, kind| {
            let modals = self.modals.clone();
            secondary(id, label).on_click(move |_, window, cx| {
                let dialog = cx.new(|cx| Dialog {
                    focus: cx.focus_handle(),
                });
                modals.update(cx, |modals, cx| {
                    modals.open(kind, "Delete this note?", dialog, window, cx);
                });
            })
        };
        section("Popups", cx)
            .child(Popover::new(secondary("popover", "Popover"), |_, cx| {
                cx.new(|cx| Dialog {
                    focus: cx.focus_handle(),
                })
            }))
            .child(open_dialog("dialog", "Dialog", ModalKind::Dialog))
            .child(secondary("alert", "Alert").on_click(|_, window, cx| {
                let button = |label: &'static str, role| AlertButton {
                    label: label.into(),
                    role,
                };
                let alert = Alert {
                    title: "Delete this note?".into(),
                    message: "You can restore it for 30 days.".into(),
                    buttons: vec![
                        button("Delete", ButtonRole::Destructive),
                        button("Cancel", ButtonRole::Cancel),
                    ],
                };
                show_alert(&alert, window, cx).detach();
            }))
            .child(
                secondary("info", "Toast").on_click(cx.listener(|this, _, _, cx| {
                    let toast = Toast::new(ToastKind::Info, "Synced")
                        .description("12 notes came from your other devices.");
                    this.toast(toast, cx);
                })),
            )
            .child(
                secondary("error", "Error").on_click(cx.listener(|this, _, _, cx| {
                    let toast = Toast::new(ToastKind::Error, "This note is not saved")
                        .description("The disk is full.")
                        .action("Try again", |_, _| {});
                    this.toast(toast, cx);
                })),
            )
            .child(
                secondary("tooltip", "Tooltip")
                    .tooltip(Tooltip::new("Makes a note").action(Box::new(NewNote))),
            )
    }

    fn list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let count =
            |count: &'static str| Label::new(count).size(LabelSize::Small).tone(Tone::Muted);
        div()
            .w(px(360.0))
            .flex()
            .flex_col()
            .child(
                ListRow::new("general", "General")
                    .icon(IconName::Settings)
                    .selected(true)
                    .on_click(cx.listener(|_, _, _, _| {})),
            )
            .child(
                ListRow::new("plugins", "Plugins")
                    .icon(IconName::Puzzle)
                    .end(count("4"))
                    .on_click(cx.listener(|_, _, _, _| {})),
            )
            .child(
                ListRow::new("history", "History")
                    .icon(IconName::History)
                    .end(count("128")),
            )
    }
}

fn handler<T: 'static>(
    cx: &Context<Gallery>,
    handler: impl Fn(&mut Gallery, T, &mut Window, &mut Context<Gallery>) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let gallery = cx.weak_entity();
    move |value, window, cx| {
        gallery
            .update(cx, |this, cx| {
                handler(this, value, window, cx);
                cx.notify();
            })
            .ok();
    }
}

fn section(title: &'static str, cx: &App) -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(10.0)).child(
        div()
            .w_full()
            .text_size(cx.theme().metrics.font_size - px(1.5))
            .text_color(cx.theme().colors.text_muted)
            .child(title),
    )
}

fn nodes(collapsed: &HashSet<SharedString>) -> Arc<[TreeNode]> {
    let mut hidden_below = None;
    NOTES
        .iter()
        .filter_map(|&(name, depth, is_folder)| {
            if hidden_below.is_some_and(|hidden| depth > hidden) {
                return None;
            }
            let id = SharedString::new_static(name);
            let is_expanded = is_folder.then(|| !collapsed.contains(&id));
            hidden_below = (is_expanded == Some(false)).then_some(depth);
            Some(TreeNode {
                id: id.clone(),
                label: id,
                icon: Some(match is_expanded {
                    Some(_) => TreeIcon::Folder,
                    None => TreeIcon::File(IconName::FileText),
                }),
                depth,
                is_expanded,
                is_page: false,
            })
        })
        .collect()
}

fn backdrop_style(cx: &App) -> BackdropStyle {
    let theme = cx.theme();
    BackdropStyle {
        window: theme.colors.background,
        color: theme.colors.sidebar.into(),
        corner_radius: px(0.0),
        is_dark: theme.is_dark(),
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = backdrop_style(cx);
        self.backdrop
            .update(cx, |backdrop, cx| backdrop.set_style(style, window, cx));
        let sidebar = self.is_sidebar_shown.then(|| self.sidebar(cx));
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .font_family(theme.fonts.ui.family.clone())
            .font_weight(theme.fonts.ui_weight)
            .line_height(theme.fonts.ui_line_height)
            .text_size(theme.metrics.font_size)
            .text_color(theme.colors.text)
            .on_action(cx.listener(|this, _: &NewNote, _, cx| {
                this.open(format!("Note {}", this.tabs.len() + 1).into(), cx);
            }))
            .on_action(cx.listener(|this, _: &Rename, _, cx| {
                this.toast(
                    Toast::new(ToastKind::Info, "Renaming needs a text field"),
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.is_sidebar_shown = !this.is_sidebar_shown;
                cx.notify();
            }))
            .children(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(theme.colors.background)
                    .when(!self.is_sidebar_shown, |main| main.pt(px(28.0)))
                    .child(self.tab_bar(cx))
                    .child(Separator::horizontal())
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("components")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .child(self.components(window, cx)),
                            )
                            .child(Scrollbar::new("scrollbar", self.scroll.clone())),
                    ),
            )
            .child(self.modals.clone())
            .child(self.toasts.clone())
    }
}

/// The content of the dialogs and of the popover.
struct Dialog {
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Dialog {}

impl Focusable for Dialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .w(px(340.0))
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Label::new("Delete this note?").size(LabelSize::Large))
            .child(
                div()
                    .text_color(cx.theme().colors.text_secondary)
                    .child("It stays in the trash for 30 days, and you can bring it back."),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("cancel", "Cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        Button::new("delete", "Delete")
                            .variant(ButtonVariant::Destructive)
                            .size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
    }
}

fn community_themes(directory: &Path) -> anyhow::Result<Vec<Arc<Theme>>> {
    let manifest = std::fs::read_to_string(directory.join("pitaya.json"))?;
    let manifest = Manifest::parse(&manifest).map_err(|error| anyhow!("{error:?}"))?;
    [ColorScheme::Light, ColorScheme::Dark]
        .into_iter()
        .map(|color_scheme| {
            let path = directory.join(manifest.stylesheet(color_scheme).as_str());
            let source = std::fs::read_to_string(&path)
                .with_context(|| format!("could not read {}", path.display()))?;
            let environment = Environment {
                viewport_width: 1120.0,
                viewport_height: 760.0,
                color_scheme,
                font_size: 16.0,
            };
            Ok(Arc::new(
                theme::resolve(&manifest, &source, environment).theme,
            ))
        })
        .collect()
}

fn main() -> anyhow::Result<()> {
    let mut themes: Vec<_> = [ColorScheme::Light, ColorScheme::Dark]
        .map(|scheme| Arc::new(Theme::builtin(scheme).clone()))
        .into();
    for directory in std::env::args_os().skip(1) {
        themes.extend(community_themes(directory.as_ref())?);
    }
    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(move |cx| {
            ui::init(cx);
            cx.bind_keys([
                KeyBinding::new(NEW_NOTE_KEYS, NewNote, None),
                KeyBinding::new("f2", Rename, None),
                KeyBinding::new(TOGGLE_SIDEBAR_KEYS, ToggleSidebar, None),
            ]);
            let bounds = Bounds::new(point(px(160.0), px(120.0)), size(px(1120.0), px(760.0)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: native_ui::settings(cx).material.window_background(),
                titlebar: Some(TitlebarOptions {
                    title: Some("Pitaya components".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(16.0), px(15.0))),
                }),
                ..WindowOptions::default()
            };
            cx.open_window(options, |window, cx| {
                cx.new(|cx| Gallery::new(themes, window, cx))
            })
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}
