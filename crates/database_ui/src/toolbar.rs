use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div,
};
use language::{Text, tr};
use properties::{
    BaseType, BuiltInType, ResolvedProperty,
    database::{EDITED_KEY, SortDirection, TITLE_KEY, View, ViewKind},
};
use property_ui::{property_icon, property_name};
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, IconSize, MenuItem, Popover, TextField,
    TextFieldEvent, ThemeContext, Tooltip, rems_from_px,
};

use crate::{
    open_database::Ready,
    page::{DatabasePage, page_item},
};

const SEARCH_WIDTH: f32 = 190.;

/// The name of the notes, which filters and orders use like a property.
pub(crate) fn title_property() -> ResolvedProperty {
    own_property(TITLE_KEY, tr!("Name").as_str(), BuiltInType::Text)
}

fn own_property(key: &str, name: &str, kind: BuiltInType) -> ResolvedProperty {
    ResolvedProperty::Observed {
        key: key.to_owned(),
        name: name.to_owned(),
        kind,
    }
}

/// The property that decides how a kind of view looks.
struct Layout {
    label: Text,
    /// What the view does without one. Some views need one.
    without: Option<Text>,
    accepts: fn(BaseType) -> bool,
    get: fn(&Ready) -> Option<&str>,
    set: fn(&mut View, Option<String>),
}

fn layout(kind: ViewKind) -> Layout {
    let group = Layout {
        label: tr!("Group By"),
        without: Some(tr!("No Groups")),
        accepts: |base| {
            matches!(
                base,
                BaseType::Select
                    | BaseType::Person
                    | BaseType::Checkbox
                    | BaseType::Text
                    | BaseType::Tags
            )
        },
        get: Ready::group_key,
        set: |view, key| view.group = key,
    };
    match kind {
        ViewKind::Table => group,
        ViewKind::Board => Layout {
            without: None,
            accepts: |base| base == BaseType::Select,
            ..group
        },
        ViewKind::Calendar => Layout {
            label: tr!("Show by Date"),
            without: None,
            accepts: |base| base == BaseType::Date,
            get: |ready| ready.database.date_key(ready.view()),
            set: |view, key| view.date = key,
        },
        ViewKind::Gallery => Layout {
            label: tr!("Card Cover"),
            without: Some(tr!("First Image in the Note")),
            accepts: |base| matches!(base, BaseType::Url | BaseType::Text),
            get: |ready| ready.view().cover.as_deref(),
            set: |view, key| view.cover = key,
        },
    }
}

/// A property as a menu shows it.
#[derive(Clone)]
pub(crate) struct Entry {
    pub key: String,
    pub name: SharedString,
    pub base: BaseType,
    pub icon: IconName,
}

impl Entry {
    pub fn new(property: &ResolvedProperty, ready: &Ready) -> Self {
        let types = &ready.database.environment().types;
        Self {
            key: property.key().to_owned(),
            name: property_name(property).to_owned().into(),
            base: property.base(types),
            icon: property_icon(property, types),
        }
    }

    fn all(ready: &Ready) -> Vec<Self> {
        let properties = ready.database.properties().iter();
        properties
            .map(|property| Self::new(property, ready))
            .collect()
    }
}

impl DatabasePage {
    pub(crate) fn search_field(window: &mut Window, cx: &mut Context<Self>) -> Entity<TextField> {
        let field = cx.new(|cx| {
            TextField::search(tr!("Search This Database"), window, cx).placeholder(tr!("Search"))
        });
        cx.subscribe_in(
            &field,
            window,
            |this, field, event, window, cx| match event {
                TextFieldEvent::Changed => {
                    let text = field.read(cx).text(cx);
                    this.rows.update(cx, |rows, cx| rows.set_search(&text, cx));
                }
                TextFieldEvent::Submitted => this.enter_view(window, cx),
                TextFieldEvent::Cancelled => this.stop_search(true, window, cx),
                TextFieldEvent::Blurred => this.stop_search(false, window, cx),
            },
        )
        .detach();
        field
    }

    pub(crate) fn start_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_searching = true;
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
    }

    /// An empty field gives its place back to the button.
    fn stop_search(&mut self, enters_view: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_searching && self.search.read(cx).text(cx).is_empty() {
            self.is_searching = false;
            if enters_view {
                self.enter_view(window, cx);
            }
            cx.notify();
        }
    }

    /// The field stands before the tools, so that none of them moves when it comes or goes.
    fn open_search_field(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let shows = self.is_searching || !self.search.read(cx).text(cx).is_empty();
        shows.then(|| {
            div()
                .w(rems_from_px(SEARCH_WIDTH))
                .pr(rems_from_px(6.))
                .child(self.search.clone())
        })
    }

    pub(crate) fn tools(&self, ready: &Ready, cx: &Context<Self>) -> impl IntoElement + use<> {
        let count = ready.view().filters.len();
        let search = Button::icon_only("search", IconName::Search, tr!("Search"))
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| this.start_search(window, cx)));
        let colors = &cx.theme().colors;
        let badge = |count: usize| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(rems_from_px(18.))
                .h(rems_from_px(18.))
                .px(rems_from_px(5.))
                .rounded_full()
                .bg(colors.accent_subtle)
                .text_color(colors.accent_text)
                .text_size(rems_from_px(11.))
                .child(count.to_string())
        };
        let filter = match count {
            0 => Button::icon_only("filter", IconName::ListFilter, tr!("Filter")),
            count => {
                let label = tr!(count, one: "{count} Filter", other: "{count} Filters");
                let face = div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(6.))
                    .child(Icon::new(IconName::ListFilter).size(IconSize::Small))
                    .child(badge(count));
                Button::content("filter", label, face)
            }
        };
        let filter = filter
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .tooltip(Tooltip::new(tr!("Filter")))
            .pressed(self.shows_filters)
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_filters = !this.shows_filters;
                cx.notify();
            }));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(2.))
            .children(self.open_search_field(cx))
            .child(
                div()
                    .debug_selector(|| "database-filter".to_owned())
                    .child(filter),
            )
            .child(self.sort_menu(ready, cx))
            .child(self.layout_menu(ready, cx))
            .child(self.columns_menu(ready, cx))
            .child(search)
    }

    fn sort_menu(&self, ready: &Ready, cx: &Context<Self>) -> Popover {
        let sort = ready.view().sort.iter().next();
        let sort = sort.map(|sort| (sort.key.clone(), sort.direction));
        let button = Button::icon_only("sort", IconName::ArrowDownUp, tr!("Sort"))
            .size(ControlSize::Small)
            .pressed(sort.is_some());
        let edited = own_property(EDITED_KEY, tr!("Last Edited").as_str(), BuiltInType::Date);
        let own = [title_property(), edited].map(|property| Entry::new(&property, ready));
        let entries: Vec<_> = own.into_iter().chain(Entry::all(ready)).collect();
        let page = cx.weak_entity();
        Popover::menu(button, move |menu, _, _| {
            let choose = |label: SharedString, key: String, direction: Option<SortDirection>| {
                page_item(label, &page, move |page, _, cx| {
                    let key = key.clone();
                    page.change_view(move |view| view.set_sort(&key, direction), cx);
                })
            };
            let shown = sort
                .as_ref()
                .map(|(key, direction)| (key.as_str(), *direction));
            let now = shown.map(|(_, direction)| direction).unwrap_or_default();
            let manual = choose(tr!("Manual").into(), String::new(), None).checked(shown.is_none());
            let menu = menu.heading(tr!("Sort By")).item(manual);
            let menu = entries.iter().fold(menu, |menu, entry| {
                let is_on = shown.is_some_and(|(key, _)| key == entry.key);
                let item = choose(entry.name.clone(), entry.key.clone(), Some(now));
                menu.item(item.checked(is_on))
            });
            let directions = [
                (tr!("Ascending"), SortDirection::Ascending),
                (tr!("Descending"), SortDirection::Descending),
            ];
            directions
                .into_iter()
                .fold(menu.separator(), |menu, (label, direction)| {
                    let key = shown.map(|(key, _)| key.to_owned());
                    let is_on = shown.is_some_and(|(_, now)| now == direction);
                    let item = choose(label.into(), key.unwrap_or_default(), Some(direction));
                    menu.item(item.checked(is_on).disabled(shown.is_none()))
                })
        })
    }

    fn layout_menu(&self, ready: &Ready, cx: &Context<Self>) -> Popover {
        let layout = layout(ready.view().kind);
        let shown = (layout.get)(ready).map(str::to_owned);
        let button = Button::icon_only("layout", IconName::Layers, layout.label)
            .size(ControlSize::Small)
            .pressed(shown.is_some());
        let mut entries = Entry::all(ready);
        entries.retain(|entry| (layout.accepts)(entry.base));
        let page = cx.weak_entity();
        Popover::menu(button, move |menu, _, _| {
            let choose = |label: SharedString, key: Option<String>| {
                let is_on = key == shown;
                let item = page_item(label, &page, move |page, _, cx| {
                    let (key, set) = (key.clone(), layout.set);
                    page.change_view(move |view| set(view, key.clone()), cx);
                });
                item.checked(is_on)
            };
            let menu = menu.heading(layout.label);
            let menu = match layout.without {
                Some(label) => menu.item(choose(label.into(), None)),
                None => menu,
            };
            if entries.is_empty() {
                let none = MenuItem::new(tr!("No property fits yet"), |_, _| {});
                return menu.item(none.disabled(true));
            }
            entries.iter().fold(menu, |menu, entry| {
                let item = choose(entry.name.clone(), Some(entry.key.clone()));
                menu.item(item.icon(entry.icon))
            })
        })
    }

    fn columns_menu(&self, ready: &Ready, cx: &Context<Self>) -> Popover {
        let button = Button::icon_only("columns", IconName::Sliders, tr!("Properties"));
        let shown = ready.database.columns(ready.view()).into_iter();
        let shown: Vec<_> = shown.map(|property| property.key().to_owned()).collect();
        let entries = Entry::all(ready);
        let page = cx.weak_entity();
        Popover::menu(button.size(ControlSize::Small), move |menu, _, _| {
            let menu = menu.heading(tr!("Shown Properties"));
            if entries.is_empty() {
                let none = MenuItem::new(tr!("Add a property to a note to see it here"), |_, _| {});
                return menu.item(none.disabled(true));
            }
            entries.iter().fold(menu, |menu, entry| {
                let key = entry.key.clone();
                let is_on = shown.contains(&key);
                let toggle = page_item(entry.name.clone(), &page, move |page, _, cx| {
                    page.toggle_column(&key, cx);
                });
                // Without a column in the settings, every property shows.
                menu.item(toggle.checked(is_on).disabled(is_on && shown.len() == 1))
            })
        })
    }
}
