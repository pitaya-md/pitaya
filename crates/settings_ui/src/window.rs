use gpui::{
    AnyView, App, AppContext, BorrowAppContext, Bounds, Context, Entity, FocusHandle, Focusable,
    FontWeight, Global, Hsla, InteractiveElement, IntoElement, ManagedView, ParentElement, Pixels,
    Rems, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions,
    div, prelude::FluentBuilder, px, relative, size, transparent_black,
};
use language::tr;
use native_ui::{Backdrop, BackdropStyle};
use settings::{Match, search};
use theme::Hook;
use ui::{
    Label, LabelSize, ListRow, ListRowKind, ModalKind, ModalLayer, Scrollbar, SelectNext,
    SelectPrevious, TextField, TextFieldEvent, ThemeContext, ThemeFont, Tone, WindowSide,
    rems_from_px, title_bar_area, traffic_lights, window_buttons, window_edges,
};

use crate::{
    CloseSettings, FindSetting, Hotkeys, LanguageInUse, SettingsPage, SettingsPages, SettingsRow,
    SettingsSection, VaultConfig, active_vault, active_vault::observe_active_vault, form::Scrolled,
    known_vaults::KnownVaults,
};

pub(crate) const CONTEXT: &str = "Settings";
const SIDEBAR_WIDTH: Rems = rems_from_px(236.);
/// How far the page is from the edges of the window.
const PAGE_MARGIN: Rems = rems_from_px(8.);
const PAGE_PADDING: Rems = rems_from_px(48.);
/// The padding in a window that is narrower than [`WIDE_WINDOW`].
const NARROW_PADDING: Rems = rems_from_px(24.);
const WIDE_WINDOW: Rems = rems_from_px(840.);
/// The row above the search, where the buttons of the window are at the left.
const WINDOW_BUTTONS_HEIGHT: Pixels = px(40.);

/// Set while the window is on its way, so that two calls do not open two of them.
#[derive(Default)]
struct Opening {
    is_opening: bool,
    /// The page to show when the window is there.
    page: Option<SharedString>,
    then: Option<Then>,
}

type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

impl Global for Opening {}

/// Opens the settings window, or brings it to the front. `page` is the id of the page to show, and
/// without one it is the page that was there last.
pub fn open_settings(page: Option<&str>, cx: &mut App) {
    show_settings(page, None, cx);
}

/// The same, and then something in the window, such as a dialog.
pub fn open_settings_and(
    page: Option<&str>,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
    cx: &mut App,
) {
    show_settings(page, Some(Box::new(then)), cx);
}

fn show_settings(page: Option<&str>, mut then: Option<Then>, cx: &mut App) {
    let page = page.map(|page| SharedString::from(page.to_owned()));
    let open = cx.windows().into_iter();
    let open: Option<WindowHandle<SettingsWindow>> =
        open.filter_map(|window| window.downcast()).next();
    if let Some(open) = open {
        let shown = open.update(cx, |settings, window, cx| {
            if let Some(page) = page.clone() {
                settings.show(&page, window, cx);
            }
            window.activate_window();
            if let Some(then) = then.take() {
                window.defer(cx, then);
            }
        });
        if shown.is_ok() {
            return;
        }
    }
    let is_opening = cx.update_default_global(|opening: &mut Opening, _| {
        opening.page = page.or(opening.page.take());
        opening.then = then.or(opening.then.take());
        std::mem::replace(&mut opening.is_opening, true)
    });
    if is_opening {
        return;
    }
    let bounds = Bounds::centered(None, size(px(1000.), px(736.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_background: native_ui::settings(cx).material.window_background(),
        window_min_size: Some(size(px(640.), px(400.))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr!("Settings").into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_id: Some(ui::app_id(cx).to_owned()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        let (page, then) = cx.update_default_global(|opening: &mut Opening, _| {
            (opening.page.take(), opening.then.take())
        });
        if let Some(then) = then {
            window.defer(cx, then);
        }
        cx.new(|cx| {
            let mut settings = SettingsWindow::new(window, cx);
            if let Some(page) = page {
                settings.show(&page, window, cx);
            }
            settings
        })
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opened.await {
            log::error!("could not open the settings: {error:#}");
        }
        cx.update(|cx| cx.set_global(Opening::default()));
    })
    .detach();
}

/// Opens a dialog over the page that `window` shows. It closes with a [`DismissEvent`] of `view`, and
/// `label` names it to assistive technology.
///
/// [`DismissEvent`]: gpui::DismissEvent
pub fn open_dialog<V: ManagedView>(
    label: impl Into<SharedString>,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(Some(settings)) = window.root::<SettingsWindow>() {
        let dialogs = settings.read(cx).dialogs.clone();
        dialogs.update(cx, |dialogs, cx| {
            dialogs.open(ModalKind::Dialog, label, view, window, cx);
        });
    }
}

/// Like [`open_dialog`], for a dialog that may keep the person from leaving it by accident.
pub fn open_asking_dialog<V: ManagedView>(
    label: impl Into<SharedString>,
    view: Entity<V>,
    may_leave: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_dialog(label, view, window, cx);
    if let Some(Some(settings)) = window.root::<SettingsWindow>() {
        let dialogs = settings.read(cx).dialogs.clone();
        dialogs.update(cx, |dialogs, _| dialogs.ask_before_leaving(may_leave));
    }
}

/// The root of the settings window: the pages and the search at the start, and a page next to them.
pub struct SettingsWindow {
    /// The page that the user chose. The first one shows while it is not there.
    page: SharedString,
    content: Option<Shown>,
    search: Entity<TextField>,
    results: Vec<Match<SearchResult>>,
    /// The result that the page shows.
    result: usize,
    material: Entity<Backdrop>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    dialogs: Entity<ModalLayer>,
    _subscriptions: [Subscription; 8],
}

struct Shown {
    page: SettingsPage,
    /// Weak, because the vault closes with its own window.
    config: Option<WeakEntity<VaultConfig>>,
    view: AnyView,
    _files: Vec<Subscription>,
}

impl Shown {
    /// What is wrong with the files that the page is about.
    fn failures(&self, cx: &App) -> Vec<SharedString> {
        let config = self.config.as_ref().and_then(WeakEntity::upgrade);
        let Some(config) = config else {
            return Vec::new();
        };
        let config = config.read(cx);
        let failures = [
            config.settings.read(cx).failure(),
            config.hotkeys.read(cx).failure(),
        ];
        failures.into_iter().flatten().cloned().collect()
    }
}

struct SearchResult {
    page: SettingsPage,
    entry: SharedString,
    label: SharedString,
    place: SharedString,
}

fn material_style(cx: &App) -> BackdropStyle {
    let theme = cx.theme();
    let background = |hook| theme.hook(hook).and_then(|hook| hook.background());
    let sidebar = background(Hook::SettingsSidebar);
    BackdropStyle {
        window: window_color(cx).unwrap_or(theme.colors.background),
        color: sidebar.unwrap_or(theme.colors.sidebar.into()),
        corner_radius: px(0.),
        is_dark: theme.is_dark(),
    }
}

/// The color that the theme sets for the window. Nothing is behind the window, so a color that lets
/// something through lies on the one of notes.
fn window_color(cx: &App) -> Option<Hsla> {
    let theme = cx.theme();
    let color = theme.hook(Hook::SettingsWindow)?.background_color()?;
    Some(theme.colors.background.blend(color))
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            TextField::search(tr!("Search settings"), window, cx).placeholder(tr!("Search"))
        });
        let scroll = ScrollHandle::new();
        cx.set_global(Scrolled {
            handle: scroll.clone(),
            found: None,
        });
        let this = cx.weak_entity();
        let handle = window.window_handle();
        let vault_changes = observe_active_vault(cx, move |cx| {
            let this = this.clone();
            // The change can come from an update of this window, which is not over yet.
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| this.refresh(window, cx))
                    })
                    .ok();
            });
        });
        let subscriptions = [
            vault_changes,
            cx.observe_global_in::<SettingsPages>(window, Self::refresh),
            cx.observe_global_in::<Hotkeys>(window, Self::refresh),
            cx.observe_global_in::<LanguageInUse>(window, |_, window, _| {
                window.set_window_title(tr!("Settings").as_str());
            }),
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Changed => this.search(window, cx),
                TextFieldEvent::Submitted => window.focus_next(cx),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
            cx.on_focus_lost(window, Self::take_focus_back),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        ];
        let style = material_style(cx);
        let mut this = Self {
            page: SharedString::default(),
            content: None,
            search,
            dialogs: cx.new(|_| ModalLayer::new()),
            results: Vec::new(),
            result: 0,
            material: cx.new(|cx| Backdrop::new(style, window, cx)),
            scroll,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.refresh(window, cx);
        window.focus(&this.search.focus_handle(cx), cx);
        this
    }

    /// The button that had the focus can be gone, and without a focus no shortcut works.
    fn take_focus_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nearest = window.focus_lost_restore_target(cx);
        window.focus(&nearest.unwrap_or_else(|| self.focus.clone()), cx);
    }

    /// Shows a page and leaves the search.
    fn show(&mut self, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_text("", cx));
        self.results.clear();
        self.go_to(page.to_owned().into(), None, window, cx);
    }

    fn go_to(
        &mut self,
        page: SharedString,
        found: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = page;
        cx.set_global(Scrolled {
            handle: self.scroll.clone(),
            found,
        });
        self.refresh(window, cx);
    }

    /// Builds the page again when it, or the vault that it is about, is another one now.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let pages = SettingsPages::shown(cx);
        let page = pages
            .iter()
            .find(|page| *page.id() == self.page)
            .or(pages.first());
        let Some(page) = page else {
            self.content = None;
            return;
        };
        let config = active_vault(cx).filter(|_| page.needs_vault());
        let weak = config.as_ref().map(Entity::downgrade);
        let shown = self.content.as_mut();
        let same = shown.filter(|shown| shown.page.is_same(page) && shown.config == weak);
        if let Some(shown) = same {
            shown.page = page.clone();
            return;
        }
        self.scroll.set_offset(gpui::Point::default());
        let view = page.build(config.as_ref(), window, cx);
        let files = config.map(|config| {
            let VaultConfig {
                settings, hotkeys, ..
            } = config.read(cx);
            let (settings, hotkeys) = (settings.clone(), hotkeys.clone());
            vec![
                cx.observe(&settings, |_, _, cx| cx.notify()),
                cx.observe(&hotkeys, |_, _, cx| cx.notify()),
            ]
        });
        self.content = view.map(|view| Shown {
            page: page.clone(),
            config: weak,
            view,
            _files: files.unwrap_or_default(),
        });
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text(cx);
        let entries: Vec<_> = SettingsPages::shown(cx)
            .into_iter()
            .flat_map(|page| {
                let entries = page.found_entries(cx).into_iter();
                entries.map(move |entry| (page.clone(), entry))
            })
            .collect();
        let entries = entries.iter().map(|(page, entry)| {
            let result = SearchResult {
                page: page.clone(),
                entry: entry.id.to_string().into(),
                label: entry.label.to_string().into(),
                place: format!("{} › {}", page.title(), entry.section).into(),
            };
            (result, entry)
        });
        self.results = search(&query, entries);
        self.select_result(0, window, cx);
        cx.notify();
    }

    fn select_result(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.result = index;
        match self.results.get(index) {
            Some(found) => {
                let page = found.item.page.id().clone();
                let entry = found.item.entry.clone();
                self.go_to(page, Some(entry), window, cx);
            }
            None => self.go_to(self.page.clone(), None, window, cx),
        }
    }

    /// Moves to another result, or to another page while nobody searches.
    fn select(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let moved = |index: usize, count: usize| {
            index
                .saturating_add_signed(step)
                .min(count.saturating_sub(1))
        };
        if self.is_searching(cx) {
            let index = moved(self.result, self.results.len());
            return self.select_result(index, window, cx);
        }
        let pages = SettingsPages::shown(cx);
        let shown = self.content.as_ref().map(|shown| shown.page.id());
        let index = pages.iter().position(|page| Some(page.id()) == shown);
        if let Some(page) = pages.get(moved(index.unwrap_or_default(), pages.len())) {
            self.go_to(page.id().clone(), None, window, cx);
        }
    }

    fn is_searching(&self, cx: &App) -> bool {
        !self.search.read(cx).text(cx).trim().is_empty()
    }

    fn find(&mut self, _: &FindSetting, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.search.focus_handle(cx), cx);
    }

    fn close(&mut self, _: &CloseSettings, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }

    fn render_pages(&self, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let shown = self.content.as_ref().map(|shown| shown.page.id().clone());
        let mut previous = None;
        let pages = SettingsPages::shown(cx).into_iter().map(|page| {
            let id = page.id().clone();
            let group = page.page_group();
            let is_first = previous.is_none();
            let title = (previous.replace(group) != Some(group)).then(|| {
                div()
                    .px(rems_from_px(8.))
                    .pt(rems_from_px(if is_first { 8. } else { 16. }))
                    .pb(rems_from_px(4.))
                    .child(
                        Label::new(group.title())
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM)
                            .tone(Tone::Secondary),
                    )
            });
            let row = ListRow::new(id.clone(), page.title())
                .icon(page.icon())
                .kind(ListRowKind::Navigation)
                .selected(Some(&id) == shown.as_ref())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to(id.clone(), None, window, cx);
                }));
            div()
                .pb(rems_from_px(2.))
                .children(title)
                .child(row)
                .into_any_element()
        });
        pages.collect()
    }

    fn render_results(&self, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        if self.results.is_empty() {
            let nothing = Label::new(tr!("No settings found")).tone(Tone::Muted);
            return vec![div().p(rems_from_px(10.)).child(nothing).into_any_element()];
        }
        let results = self.results.iter().enumerate().map(|(index, found)| {
            ListRow::new(("result", index), found.item.label.clone())
                .highlights(found.ranges.clone())
                .detail(found.item.place.clone(), Vec::new())
                .selected(index == self.result)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_result(index, window, cx);
                }))
                .into_any_element()
        });
        results.collect()
    }

    fn render_sidebar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let rows = if self.is_searching(cx) {
            self.render_results(cx)
        } else {
            self.render_pages(cx)
        };
        let list = div()
            .id("settings-pages")
            .size_full()
            .overflow_y_scroll()
            .children(rows);
        let buttons = window_buttons(WindowSide::Left, close_window, window, cx);
        let has_top = buttons.is_some() || traffic_lights(window) > Pixels::ZERO;
        let sidebar = cx.theme().refine(div(), Hook::SettingsSidebar);
        sidebar
            // The material shows it already.
            .bg(transparent_black())
            .relative()
            .flex_none()
            .w(SIDEBAR_WIDTH)
            .max_w(relative(0.36))
            .h_full()
            .child(
                div()
                    .key_context("SettingsSidebar")
                    .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                        this.select(1, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &SelectPrevious, window, cx| {
                        this.select(-1, window, cx);
                    }))
                    .occlude()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .px(rems_from_px(10.))
                    .pt(rems_from_px(12.))
                    .when(has_top, |sidebar| {
                        sidebar.pt_0().child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .h(WINDOW_BUTTONS_HEIGHT)
                                .children(buttons)
                                .child(title_bar_area().flex_1().h_full()),
                        )
                    })
                    .child(self.search.clone())
                    .child(div().flex_1().min_h_0().child(list)),
            )
    }

    fn render_page(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let shown = self.content.as_ref();
        let title = shown.map(|shown| shown.page.heading_text());
        let has_other_vaults = KnownVaults::open_count(cx) > 1;
        let vault = shown.filter(|_| has_other_vaults).and_then(|shown| {
            let config = shown.config.as_ref()?.upgrade()?;
            Some(config.read(cx).name())
        });
        let failures = shown.map(|shown| shown.failures(cx)).unwrap_or_default();
        let buttons = window_buttons(WindowSide::Right, close_window, window, cx);
        let is_wide = window.viewport_size().width >= WIDE_WINDOW.to_pixels(window.rem_size());
        let padding = if is_wide {
            PAGE_PADDING
        } else {
            NARROW_PADDING
        };
        let theme = cx.theme();
        let sheet = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(theme.metrics.card_radius)
            .border_1()
            .border_color(theme.colors.sidebar_border)
            .bg(window_color(cx).unwrap_or(theme.colors.background))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .child(
                        title_bar_area()
                            .flex_1()
                            .min_w_0()
                            .px(padding)
                            .pt(rems_from_px(22.))
                            .pb(rems_from_px(12.))
                            .flex()
                            .items_baseline()
                            .gap(rems_from_px(8.))
                            .children(title.map(|title| {
                                div()
                                    .id("settings-title")
                                    .text_size(rems_from_px(20.))
                                    .line_height(relative(1.3))
                                    .font_weight(FontWeight::MEDIUM)
                                    .role(Role::Heading)
                                    .child(title)
                            }))
                            .children(vault.map(|vault| Label::new(vault).tone(Tone::Muted))),
                    )
                    .children(buttons.map(|buttons| buttons.p(rems_from_px(8.)))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("settings-page")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(padding)
                            // Keeps the ring of a field at the start from being cut.
                            .pt(rems_from_px(2.))
                            .pb(rems_from_px(32.))
                            .children(failures.into_iter().enumerate().map(|(index, failure)| {
                                let row = SettingsRow::new(
                                    format!("failure-{index}"),
                                    tr!("There is a problem with a settings file"),
                                )
                                .problem(Some(failure));
                                div()
                                    .mb(rems_from_px(16.))
                                    .child(SettingsSection::untitled().child(row))
                            }))
                            .children(shown.map(|shown| shown.view.clone())),
                    )
                    .child(Scrollbar::new("settings-scrollbar", self.scroll.clone())),
            );
        div()
            // The material below would take the mouse and its wheel otherwise.
            .occlude()
            .flex_1()
            .min_w_0()
            .h_full()
            .py(PAGE_MARGIN)
            .pr(PAGE_MARGIN)
            .child(sheet)
    }
}

fn close_window(window: &mut Window, _: &mut App) {
    window.remove_window();
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = material_style(cx);
        self.material
            .update(cx, |material, cx| material.set_style(style, window, cx));
        let theme = cx.theme();
        let content = div()
            .theme_font(&theme.fonts.ui)
            .text_size(theme.metrics.font_size)
            .text_color(theme.colors.text);
        let content = theme
            .refine(content, Hook::SettingsWindow)
            // The material and the page have the colors.
            .bg(transparent_black())
            .relative()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::close))
            .size_full()
            .flex()
            .child(div().absolute().inset_0().child(self.material.clone()))
            .child(self.render_sidebar(window, cx))
            .child(self.render_page(window, cx))
            .child(self.dialogs.clone());
        ui::set_rem_size(window, cx);
        window_edges(content, window, cx)
    }
}
