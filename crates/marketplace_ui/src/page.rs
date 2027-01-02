use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Rems, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div,
    prelude::FluentBuilder,
};
use language::{Text, tr};
use markdown_ui::ReadingText;
use marketplace::{Browse, Catalog, Entry, GroupKind, Kind, Sort};
use plugin_ui::Plugins;
use settings_ui::DeviceConfig;
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, Label, LabelSize, ListRow, MenuItem,
    Popover, Scrollbar, SegmentedControl, Spinner, TextField, TextFieldEvent, ThemeContext, Tone,
    rems_from_px,
};
use workspace::{Item, ItemEvent, ItemKind, OpenItem};

use crate::{
    Linked,
    store::{Key, Loaded, Marketplace, Place, key},
    templates::TemplateMarket,
};

const LIST_WIDTH: Rems = rems_from_px(320.);
const DETAIL_WIDTH: Rems = rems_from_px(680.);
const STALE: Text =
    tr!("Pitaya could not reach the marketplace. This is the last list that it read.");
/// Below this width, the list and what it leads to take turns.
const TWO_COLUMNS: Rems = rems_from_px(720.);

/// Finds, installs, updates and removes plugins and themes, and adds templates.
pub struct MarketplacePage {
    pub(crate) store: Entity<Marketplace>,
    pub(crate) place: Option<Place>,
    kind: Kind,
    /// Whether the templates show instead of plugins or themes.
    shows_templates: bool,
    templates: Entity<TemplateMarket>,
    sort: Sort,
    search: Entity<TextField>,
    /// The entry whose own page shows.
    chosen: Option<Key>,
    pub(crate) readme: Option<Entity<ReadingText>>,
    /// Whether the versions and links of the entry show.
    pub(crate) shows_source: bool,
    list_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    width: Pixels,
    _subscriptions: Vec<Subscription>,
}

impl MarketplacePage {
    pub const ID: &'static str = "marketplace";

    pub(crate) fn kind(store: Entity<Marketplace>) -> ItemKind {
        let open = move |request, window: &mut Window, cx: &mut App| {
            let store = store.clone();
            Task::ready(Ok(cx.new(|cx| Self::new(store, &request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Marketplace"), open).icon(IconName::Grid)
    }

    fn new(
        store: Entity<Marketplace>,
        request: &OpenItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = &request.vault.read(cx).config().clone();
        let search = cx.new(|cx| {
            TextField::search(tr!("Search the marketplace"), window, cx).placeholder(tr!("Search"))
        });
        let settings = config.read(cx).settings.clone();
        let detail_scroll = ScrollHandle::new();
        let templates = cx.new(|cx| TemplateMarket::new(config, detail_scroll.clone(), window, cx));
        let mut subscriptions = vec![
            cx.observe(&store, |this, _, cx| this.follow_store(cx)),
            cx.observe(config, |_, _, cx| cx.notify()),
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(&DeviceConfig::store(cx).clone(), |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, search, event, cx| {
                if *event == TextFieldEvent::Changed {
                    let query = search.read(cx).text(cx);
                    this.templates
                        .update(cx, |templates, cx| templates.search(query, cx));
                    cx.notify();
                }
            }),
            cx.observe(&templates, |_, _, cx| cx.notify()),
            cx.observe_global::<Linked>(Self::follow_link),
        ];
        let plugins = Plugins::of_config(config, cx);
        if let Some(plugins) = &plugins {
            subscriptions.push(cx.observe(plugins, |_, _, cx| cx.notify()));
        }
        store.update(cx, Marketplace::refresh);
        let mut this = Self {
            store,
            place: plugins.map(|plugins| Place::new(config, &plugins)),
            kind: Kind::Plugin,
            shows_templates: false,
            templates,
            sort: Sort::default(),
            search,
            chosen: None,
            readme: None,
            shows_source: false,
            list_scroll: ScrollHandle::new(),
            detail_scroll,
            width: Pixels::ZERO,
            _subscriptions: subscriptions,
        };
        this.follow_link(cx);
        this
    }

    /// Shows the entry of a link, or the list when the marketplace does not have it.
    fn follow_link(&mut self, cx: &mut Context<Self>) {
        let linked = cx.try_global::<Linked>().cloned().unwrap_or_default();
        match linked {
            Linked::Nothing => return,
            Linked::Kind(kind) => {
                self.shows_templates = false;
                self.kind = kind;
                self.chosen = None;
                self.readme = None;
                cx.notify();
            }
            Linked::Entry((kind, id)) => {
                self.shows_templates = false;
                self.kind = kind;
                self.chosen = Some((kind, id));
                self.readme = None;
                self.follow_store(cx);
            }
            Linked::Template(link) => {
                self.show_templates(cx);
                self.templates
                    .update(cx, |templates, cx| templates.open_link(link, cx));
            }
        }
        cx.set_global(Linked::Nothing);
        self.scroll_to_start();
    }

    fn scroll_to_start(&mut self) {
        self.shows_source = false;
        self.detail_scroll.set_offset(gpui::Point::default());
    }

    fn show_templates(&mut self, cx: &mut Context<Self>) {
        self.shows_templates = true;
        self.chosen = None;
        self.readme = None;
        self.templates.update(cx, TemplateMarket::start);
        cx.notify();
    }

    /// The page of an entry needs its text again after the lists were read again.
    fn follow_store(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.chosen_entry(cx) {
            self.store
                .update(cx, |store, cx| store.look_into(&entry, cx));
        }
        cx.notify();
    }

    fn chosen_entry(&self, cx: &Context<Self>) -> Option<Entry> {
        let (kind, id) = self.chosen.as_ref()?;
        let catalog = self.store.read(cx).catalog.ready();
        let listed = catalog.and_then(|catalog| catalog.entry(*kind, id));
        listed.cloned().or_else(|| {
            let mut entries = self.place.as_ref()?.entries(*kind, cx).into_iter();
            entries.find(|entry| entry.id == *id)
        })
    }

    fn choose(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        self.chosen = Some(key(entry));
        self.readme = None;
        self.store
            .update(cx, |store, cx| store.look_into(entry, cx));
        self.scroll_to_start();
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.templates.update(cx, TemplateMarket::go_back);
        self.chosen = None;
        self.readme = None;
        self.scroll_to_start();
        cx.notify();
    }

    fn is_narrow(&self, window: &Window) -> bool {
        self.width > Pixels::ZERO && self.width < TWO_COLUMNS.to_pixels(window.rem_size())
    }

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let title = div()
            .id("marketplace-title")
            .flex_1()
            .pl(rems_from_px(8.))
            .text_size(rems_from_px(20.))
            .font_weight(FontWeight::MEDIUM)
            .role(Role::Heading)
            .child(tr!("Marketplace").as_str());
        let this = cx.weak_entity();
        let current = self.sort;
        let sort = Button::icon_only("marketplace-sort", IconName::Sliders, tr!("Sort"));
        let sort = Popover::menu(sort, move |menu, _, _| {
            Sort::ALL.into_iter().fold(menu, |menu, sort| {
                let this = this.clone();
                let choose = move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.sort = sort;
                        cx.notify();
                    })
                    .ok();
                };
                menu.item(MenuItem::new(sort.label(), choose).checked(sort == current))
            })
        });
        let templates = self.shows_templates.then(|| self.templates.clone());
        let is_refreshing = match &templates {
            Some(templates) => templates.read(cx).is_listing(),
            None => self.store.read(cx).is_refreshing,
        };
        let store = self.store.clone();
        let refresh = Button::icon_only("marketplace-refresh", IconName::Reload, tr!("Refresh"))
            .disabled(is_refreshing)
            .on_click(move |_, _, cx| match &templates {
                Some(templates) => templates.update(cx, TemplateMarket::refresh),
                None => store.update(cx, Marketplace::refresh),
            });
        div()
            .flex()
            .items_center()
            .child(title)
            .children((!self.shows_templates).then_some(sort))
            .child(refresh)
    }

    fn render_kinds(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        SegmentedControl::new(
            "marketplace-kind",
            tr!("What to browse"),
            [tr!("Plugins"), tr!("Themes"), tr!("Templates")],
            match (self.shows_templates, self.kind) {
                (true, _) => 2,
                (false, Kind::Theme) => 1,
                (false, Kind::Plugin) => 0,
            },
        )
        .on_select(cx.processor(|this, index: usize, _, cx| {
            match Kind::ALL.get(index) {
                Some(kind) if this.kind != *kind || this.shows_templates => {
                    this.kind = *kind;
                    this.shows_templates = false;
                    this.chosen = None;
                    this.readme = None;
                }
                Some(_) => {}
                None => this.show_templates(cx),
            }
            this.list_scroll.set_offset(gpui::Point::default());
            this.scroll_to_start();
            cx.notify();
        }))
    }

    fn render_groups(&self, catalog: &Catalog, cx: &Context<Self>) -> Vec<AnyElement> {
        let query = self.search.read(cx).text(cx);
        let place = self.place.as_ref();
        let entries = place.map(|place| place.entries(self.kind, cx));
        let browse = Browse {
            kind: self.kind,
            query: &query,
            sort: self.sort,
            installed: entries.as_deref().unwrap_or_default(),
        };
        let installed = |id: &_| {
            let installed = place?.installed(self.kind, id, cx)?;
            Some(installed.version.to_string())
        };
        let groups = catalog.browse(&browse, installed);
        if groups.is_empty() && self.store.read(cx).catalog.ready().is_none() {
            return Vec::new();
        }
        if groups.is_empty() {
            let nothing = match (query.trim().is_empty(), self.kind) {
                (false, _) => tr!("Nothing matches your search"),
                (true, Kind::Plugin) => tr!("The marketplace has no plugins"),
                (true, Kind::Theme) => tr!("The marketplace has no themes"),
            };
            return vec![list_note(nothing).into_any_element()];
        }
        let groups = groups.into_iter().map(|group| {
            let title = match group.kind {
                GroupKind::Updates => tr!("To Update"),
                GroupKind::Installed => tr!("Installed"),
                GroupKind::Available => tr!("Discover"),
            };
            let is_update = group.kind == GroupKind::Updates;
            let rows = group.entries.into_iter();
            let rows = rows.map(|entry| self.render_row(entry, is_update, cx));
            list_group(title).children(rows).into_any_element()
        });
        groups.collect()
    }

    fn render_row(
        &self,
        entry: &Entry,
        is_update: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_chosen = self.chosen.as_ref() == Some(&key(entry));
        let id = SharedString::from(format!("entry-{}", entry.id));
        let chosen = entry.clone();
        let row = ListRow::new(id, entry.name.clone())
            .selected(is_chosen)
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&chosen, cx)));
        let Some(place) = &self.place else {
            return row;
        };
        if self.store.read(cx).is_working(place, entry) {
            return row.end(Spinner::new("marketplace-row-working", tr!("Working")));
        }
        if is_update {
            let (store, place, entry) = (self.store.clone(), place.clone(), entry.clone());
            let update = Button::new(format!("update-{}", entry.id), tr!("Update"))
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Small)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    store.update(cx, |store, cx| store.install(&place, &entry, cx));
                });
            return row.end(update);
        }
        if entry.kind == Kind::Theme && place.uses_theme(entry, cx) {
            let color = cx.theme().colors.accent;
            return row.end(Icon::new(IconName::Check).color(color));
        }
        row
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_templates = self.shows_templates;
        let kinds = has_templates.then(|| {
            self.templates.update(cx, |templates, cx| {
                templates.render_kinds(cx).into_any_element()
            })
        });
        let rows = if has_templates {
            self.templates
                .update(cx, |templates, cx| templates.render_list(cx))
        } else {
            match &self.store.read(cx).catalog {
                Loaded::Loading => {
                    vec![
                        div()
                            .flex()
                            .justify_center()
                            .p(rems_from_px(20.))
                            .child(Spinner::new("marketplace-loading", tr!("Loading")))
                            .into_any_element(),
                    ]
                }
                Loaded::Failed(problem) => {
                    let store = self.store.clone();
                    let retry = move |cx: &mut App| store.update(cx, Marketplace::refresh);
                    let problem = list_problem(
                        tr!("The marketplace did not load"),
                        problem.clone(),
                        retry,
                        cx,
                    );
                    let mut rows = self.render_groups(&Catalog::default(), cx);
                    rows.push(problem);
                    rows
                }
                Loaded::Ready(catalog) => {
                    let stale = self.store.read(cx).stale.is_some();
                    let note = stale.then(|| list_note(STALE).into_any_element());
                    let groups = self.render_groups(&catalog.clone(), cx);
                    note.into_iter().chain(groups).collect()
                }
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .px(rems_from_px(16.))
            .pt(rems_from_px(12.))
            .child(self.render_header(cx))
            .child(self.search.clone())
            .child(div().flex().child(self.render_kinds(cx)))
            .children(kinds.map(|kinds| div().flex().child(kinds)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("marketplace-list")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.list_scroll)
                            .pb(rems_from_px(16.))
                            .children(rows),
                    )
                    .child(Scrollbar::new(
                        "marketplace-list-scrollbar",
                        self.list_scroll.clone(),
                    )),
            )
            .into_any_element()
    }

    fn render_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.shows_templates {
            return self
                .templates
                .update(cx, |templates, cx| templates.render_chosen(cx));
        }
        let entry = self.chosen_entry(cx)?;
        Some(self.render_detail(&entry, window, cx).into_any_element())
    }

    fn has_chosen(&self, cx: &Context<Self>) -> bool {
        if self.shows_templates {
            self.templates.read(cx).is_open()
        } else {
            self.chosen_entry(cx).is_some()
        }
    }

    fn render_side(
        &mut self,
        is_narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(chosen) = self.render_chosen(window, cx) else {
            let what = match (self.shows_templates, self.kind) {
                (true, _) => tr!("Choose a template to see what is in it"),
                (false, Kind::Plugin) => tr!("Choose a plugin to see what it does"),
                (false, Kind::Theme) => tr!("Choose a theme to see how it looks"),
            };
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Label::new(what).tone(Tone::Muted))
                .into_any_element();
        };
        let back = is_narrow.then(|| {
            let back = Button::new("marketplace-back", tr!("Marketplace"))
                .variant(ButtonVariant::Ghost)
                .icon(IconName::ChevronLeft)
                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)));
            div().flex().pb(rems_from_px(12.)).child(back)
        });
        let padding = rems_from_px(if is_narrow { 20. } else { 40. });
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("marketplace-detail")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.detail_scroll)
                    .px(padding)
                    .pt(rems_from_px(if is_narrow { 12. } else { 44. }))
                    .pb(rems_from_px(40.))
                    .child(
                        div()
                            .w_full()
                            .max_w(DETAIL_WIDTH)
                            .mx_auto()
                            .children(back)
                            .child(chosen),
                    ),
            )
            .child(Scrollbar::new(
                "marketplace-detail-scrollbar",
                self.detail_scroll.clone(),
            ))
            .into_any_element()
    }
}

/// The rows below one title in the list.
pub(crate) fn list_group(title: impl Into<SharedString>) -> gpui::Div {
    div().pt(rems_from_px(12.)).child(
        div().px(rems_from_px(10.)).pb(rems_from_px(4.)).child(
            Label::new(title)
                .size(LabelSize::Small)
                .weight(FontWeight::MEDIUM)
                .tone(Tone::Secondary),
        ),
    )
}

pub(crate) fn list_note(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .p(rems_from_px(10.))
        .text_center()
        .child(Label::new(text).tone(Tone::Muted))
}

/// Says why there is no list, with a way to ask for it again.
pub(crate) fn list_problem(
    title: Text,
    problem: SharedString,
    retry: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let color = cx.theme().colors.text_secondary;
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(rems_from_px(8.))
        .px(rems_from_px(10.))
        .py(rems_from_px(32.))
        .text_center()
        .child(Label::new(title).weight(FontWeight::MEDIUM))
        .child(div().text_color(color).child(problem))
        .child(
            Button::new("marketplace-retry", tr!("Try Again"))
                .variant(ButtonVariant::Secondary)
                .on_click(move |_, _, cx| retry(cx)),
        )
        .into_any_element()
}

impl EventEmitter<ItemEvent> for MarketplacePage {}

impl Focusable for MarketplacePage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Item for MarketplacePage {
    fn title(&self, _: &App) -> SharedString {
        tr!("Marketplace").into()
    }
}

impl Render for MarketplacePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_narrow = self.is_narrow(window);
        let has_chosen = self.has_chosen(cx);
        let shows_list = !is_narrow || !has_chosen;
        let shows_side = !is_narrow || has_chosen;
        let list = shows_list.then(|| self.render_list(cx));
        let side = shows_side.then(|| self.render_side(is_narrow, window, cx));
        let border = cx.theme().colors.border;
        let this = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                this.update(cx, |this, cx| {
                    if this.width != bounds.size.width {
                        this.width = bounds.size.width;
                        cx.notify();
                    }
                })
                .ok();
            },
            |_, (), _, _| {},
        );
        div()
            .relative()
            .size_full()
            .flex()
            .child(measure.absolute().inset_0())
            .children(list.map(|list| {
                div()
                    .h_full()
                    .map(|column| {
                        if is_narrow {
                            column.w_full()
                        } else {
                            column
                                .flex_none()
                                .w(LIST_WIDTH)
                                .border_r_1()
                                .border_color(border)
                        }
                    })
                    .child(list)
            }))
            .children(side.map(|side| div().flex_1().min_w_0().h_full().child(side)))
    }
}
