use std::{
    cell::Cell,
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Pixels,
    Point, SharedString, Styled, Task, WeakEntity, Window, div, point, px,
};
use markdown::Frontmatter;
use rustc_hash::FxHashSet;
use search::{CancelToken, FilterKey, Query, Snippet, TokenKind};
use serde::{Deserialize, Serialize};
use ui::{
    Button, ControlSize, FindChips, IconName, Label, LabelSize, ListRow, ListRowKind, Menu,
    MenuItem, Popover, Tone, Tooltip, rems_from_px,
};
use vault::{StatePath, StatePathError, Vault, VaultPath};

use crate::{
    actions::FilterSearch,
    app_state::{AppStore, SearchOrder},
    note_view::title,
    panel::{OpenPanel, Panel, PanelEvent, PanelKind, Side},
    picker::{Picker, PickerDelegate},
    search_index::SearchIndex,
    workspace_view::Workspace,
};

pub type VaultSearch = Picker<TextDelegate>;

const MOST_NOTES: usize = 100;
const MOST_READERS: usize = 4;
const MOST_SNIPPETS: usize = 3;
const MOST_RECENT: usize = 10;
const MOST_SUGGESTIONS: usize = 6;
/// One letter starts too many words to offer a filter for it.
const SHORTEST_KEY: usize = 2;
/// As wide as the button before a note.
const TOGGLE_WIDTH: f32 = 20.;
/// The space between a button and the menu below it.
const MENU_GAP: f32 = 4.;
const LOCAL_STATE: &str = "local.json";

/// The text of every note in the vault.
pub struct TextDelegate {
    vault: Vault,
    index: Entity<SearchIndex>,
    workspace: WeakEntity<Workspace>,
    query: String,
    /// The notes whose places are hidden.
    collapsed: FxHashSet<VaultPath>,
    cancel: CancelToken,
    /// Opens the menu of the filters when the button for it is drawn next.
    opens_options: Rc<Cell<bool>>,
}

/// A row of the search.
pub enum TextRow {
    /// A filter that the user can start, such as `tag:`.
    Key {
        key: FilterKey,
        /// The whole query with it.
        query: String,
    },
    /// What the user searched for before.
    Recent {
        query: String,
        is_first: bool,
    },
    /// Completes the filter at the end of the query.
    Filter {
        name: String,
        /// The whole query with it.
        query: String,
        count: usize,
    },
    Note {
        note: Arc<FoundNote>,
        is_collapsed: bool,
    },
    Place {
        note: Arc<FoundNote>,
        index: usize,
    },
}

/// A note with what the query matches in it.
pub struct FoundNote {
    pub path: VaultPath,
    pub marked_title: Vec<Range<usize>>,
    /// How often the text has the query, also past the places.
    pub count: usize,
    pub places: Vec<FoundPlace>,
}

pub struct FoundPlace {
    pub snippet: Snippet,
    /// The first match of the snippet in the whole file.
    pub range: Option<Range<usize>>,
}

#[derive(Debug, thiserror::Error)]
enum HistoryError {
    #[error(transparent)]
    Path(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    /// The latest first.
    search_history: Vec<String>,
}

impl VaultSearch {
    pub const ID: &'static str = "search";

    pub(crate) fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            let OpenPanel {
                vault, workspace, ..
            } = request;
            let vault = vault.read(cx);
            let (vault, index) = (vault.vault().clone(), vault.search().clone());
            let delegate = TextDelegate::new(vault, index, workspace);
            cx.new(|cx| Self::in_sidebar(delegate, window, cx))
        };
        PanelKind::new(Self::ID, "Search", IconName::Search, Side::Left, open)
    }

    /// Opens the menu of the filters and the orders, also when the search was not shown before.
    pub(crate) fn open_options(&mut self, cx: &mut Context<Self>) {
        self.delegate().opens_options.set(true);
        cx.notify();
    }

    /// Puts a filter after the query, for the user to complete.
    fn start_filter(&mut self, key: FilterKey, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let (before, _) = split_open_filter(&query);
        let before = before.trim_end();
        let space = if before.is_empty() { "" } else { " " };
        let query = format!("{before}{space}{}:", key.name());
        self.continue_query(&query, window, cx);
    }

    fn sort(&mut self, order: SearchOrder, window: &mut Window, cx: &mut Context<Self>) {
        AppStore::update(cx, |state| state.search_order = order);
        self.search(window, cx);
    }

    fn toggle_places(&mut self, note: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let collapsed = &mut self.delegate_mut().collapsed;
        if !collapsed.remove(note) {
            collapsed.insert(note.clone());
        }
        self.refresh(window, cx);
    }

    fn collapse_all(&mut self, is_collapsed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let notes = self.matches().iter().filter_map(TextRow::note);
        let notes = notes.filter(|_| is_collapsed);
        let collapsed = notes.map(|note| note.path.clone()).collect();
        self.delegate_mut().collapsed = collapsed;
        self.refresh(window, cx);
    }
}

impl EventEmitter<PanelEvent> for VaultSearch {}

impl Panel for VaultSearch {
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_over(window, cx);
    }
}

impl TextRow {
    fn note(&self) -> Option<&Arc<FoundNote>> {
        match self {
            Self::Note { note, .. } => Some(note),
            _ => None,
        }
    }
}

impl TextDelegate {
    pub fn new(vault: Vault, index: Entity<SearchIndex>, workspace: WeakEntity<Workspace>) -> Self {
        Self {
            vault,
            index,
            workspace,
            query: String::new(),
            collapsed: FxHashSet::default(),
            cancel: CancelToken::new(),
            opens_options: Rc::default(),
        }
    }

    /// Keeps the query for the next time, because it led to a note.
    fn remember(&self, cx: &App) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        let vault = self.vault.clone();
        cx.background_spawn(async move {
            if let Err(error) = write_history(&vault, &query) {
                log::error!("the search was not remembered: {error}");
            }
        })
        .detach();
    }

    fn open(&self, row: &TextRow, is_aside: bool, window: &mut Window, cx: &mut App) {
        let (note, place) = match row {
            TextRow::Key { query, .. }
            | TextRow::Recent { query, .. }
            | TextRow::Filter { query, .. } => {
                let query = query.clone();
                let search = move |panel: &mut VaultSearch,
                                   _: &mut Window,
                                   cx: &mut Context<VaultSearch>| {
                    panel.set_query(&query, cx);
                };
                return change_search(&self.workspace, search, window, cx);
            }
            TextRow::Note { note, .. } => (note, note.places.first()),
            TextRow::Place { note, index } => (note, note.places.get(*index)),
        };
        self.remember(cx);
        let (path, range) = (
            note.path.clone(),
            place.and_then(|place| place.range.clone()),
        );
        self.workspace
            .update(cx, |workspace, cx| {
                if is_aside {
                    workspace.open_to_side(path.clone(), window, cx);
                }
                workspace.open_path(path, range, window, cx);
            })
            .ok();
    }
}

/// Changes the panel after the update that it is in.
fn change_search(
    workspace: &WeakEntity<Workspace>,
    change: impl FnOnce(&mut VaultSearch, &mut Window, &mut Context<VaultSearch>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let workspace = workspace.clone();
    window.defer(cx, move |window, cx| {
        let panel = workspace.upgrade();
        let panel = panel.and_then(|workspace| workspace.read(cx).panel::<VaultSearch>());
        if let Some(panel) = panel {
            panel.update(cx, |panel, cx| change(panel, window, cx));
        }
    });
}

fn write_history(vault: &Vault, query: &str) -> Result<(), HistoryError> {
    vault.update_state(&StatePath::parse(LOCAL_STATE)?, |state: &mut LocalState| {
        state.search_history.retain(|old| old != query);
        state.search_history.insert(0, query.to_owned());
        state.search_history.truncate(MOST_RECENT);
    })?;
    Ok(())
}

fn read_history(vault: &Vault) -> Result<Vec<String>, HistoryError> {
    let state: Option<LocalState> = vault.read_state(&StatePath::parse(LOCAL_STATE)?)?;
    let mut history = state.unwrap_or_default().search_history;
    history.truncate(MOST_RECENT);
    Ok(history)
}

/// The best notes with the query, each with the first places in its text.
pub(crate) fn find(
    query: &str,
    index: &search::Snapshot,
    vault: &Vault,
    most: usize,
    order: SearchOrder,
    cancel: &CancelToken,
) -> Vec<FoundNote> {
    let query = Query::parse(query);
    if query.is_empty() {
        return Vec::new();
    }
    let compare = |left: &search::Note, right: &search::Note| order.compare(left, right);
    let Ok(results) = index.search_sorted(&query, most, cancel, compare) else {
        return Vec::new();
    };
    let paths = results.hits.iter();
    let paths: Vec<_> = paths
        .filter_map(|hit| VaultPath::parse(&hit.note.path).ok())
        .collect();
    let next = AtomicUsize::new(0);
    let read = || {
        let mut found = Vec::new();
        while !cancel.is_cancelled() {
            let place = next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = paths.get(place) else {
                break;
            };
            match vault.read(path) {
                Ok(note) => found.push((place, find_in_note(&query, path.clone(), &note.text))),
                Err(error) => log::debug!("left out of the results: {error}"),
            }
        }
        found
    };
    // One core stays free for the window.
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let readers = (cores - 1).clamp(1, MOST_READERS).min(paths.len());
    let mut found = thread::scope(|scope| {
        let others: Vec<_> = (1..readers)
            .map_while(|_| thread::Builder::new().spawn_scoped(scope, read).ok())
            .collect();
        let mut found = read();
        for other in others {
            match other.join() {
                Ok(more) => found.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        found
    });
    if cancel.is_cancelled() {
        return Vec::new();
    }
    found.sort_unstable_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, note)| note).collect()
}

fn find_in_note(query: &Query, path: VaultPath, text: &str) -> FoundNote {
    let body_start = Frontmatter::read(text).map_or(0, |frontmatter| frontmatter.range().end);
    let body = &text[body_start..];
    let matches = query.matches(body, MOST_SNIPPETS);
    let mut line_starts = std::iter::once(0).chain(body.match_indices('\n').map(|(at, _)| at + 1));
    let mut next_line = 0;
    let mut places = Vec::with_capacity(matches.snippets.len());
    for snippet in matches.snippets {
        // Two snippets can come from one long line.
        let line_start = if snippet.line < next_line {
            None
        } else {
            let start = line_starts.nth(snippet.line - next_line);
            next_line = snippet.line + 1;
            start
        };
        let start = line_start.or_else(|| {
            let last: &FoundPlace = places.last()?;
            Some(last.range.as_ref()?.end - body_start)
        });
        let first = start.and_then(|start| {
            let mut ranges = matches.ranges.iter();
            ranges.find(|range| range.start >= start)
        });
        places.push(FoundPlace {
            snippet,
            range: first.map(|range| range.start + body_start..range.end + body_start),
        });
    }
    FoundNote {
        marked_title: query.highlights(title(&path)),
        path,
        count: matches.ranges.len(),
        places,
    }
}

/// The filters whose name starts as the last word of the query does.
fn filters(query: &str) -> impl Iterator<Item = TextRow> + use<> {
    let start = last_word(query);
    let (before, typed) = (query[..start].to_owned(), query[start..].to_lowercase());
    let keys = FilterKey::ALL.into_iter();
    let keys = keys.filter(move |key| key.name().starts_with(&typed) && key.name() != typed);
    keys.map(move |key| TextRow::Key {
        key,
        query: format!("{before}{}:", key.name()),
    })
}

/// Cuts off a filter without a value at the end of the query, such as `tag:`.
fn split_open_filter(query: &str) -> (&str, Option<FilterKey>) {
    let (before, last) = query.split_at(last_word(query));
    let name = last.strip_suffix(':');
    let key = name.and_then(|name| {
        let mut keys = FilterKey::ALL.into_iter();
        keys.find(|key| name.eq_ignore_ascii_case(key.name()))
    });
    (if key.is_some() { before } else { query }, key)
}

fn icon_and_label(key: FilterKey) -> (IconName, &'static str) {
    match key {
        FilterKey::Path => (IconName::Folder, "Folder"),
        FilterKey::File => (IconName::File, "Note Name"),
        FilterKey::Tag => (IconName::Tag, "Tag"),
    }
}

/// The filters and the orders of the search. A filter goes into the field, where the user completes
/// it.
fn options_menu(menu: Menu, shown: SearchOrder, workspace: &WeakEntity<Workspace>) -> Menu {
    let menu = FilterKey::ALL
        .into_iter()
        .fold(menu.heading("Filter By"), |menu, key| {
            let (icon, label) = icon_and_label(key);
            let start = move |search: &mut VaultSearch,
                              window: &mut Window,
                              cx: &mut Context<VaultSearch>| {
                search.start_filter(key, window, cx);
            };
            menu.item(search_item(label, workspace, start).icon(icon))
        });
    let menu = menu.separator().heading("Sort By");
    SearchOrder::ALL.into_iter().fold(menu, |menu, order| {
        let sort =
            move |search: &mut VaultSearch, window: &mut Window, cx: &mut Context<VaultSearch>| {
                search.sort(order, window, cx);
            };
        menu.item(search_item(order.label(), workspace, sort).checked(order == shown))
    })
}

fn search_item(
    label: &'static str,
    workspace: &WeakEntity<Workspace>,
    change: impl Fn(&mut VaultSearch, &mut Window, &mut Context<VaultSearch>) + Copy + 'static,
) -> MenuItem {
    let workspace = workspace.clone();
    MenuItem::new(label, move |window, cx| {
        change_search(&workspace, change, window, cx);
    })
}

/// Opens the menu without a click on its button.
fn show_options_at(
    button: Point<Pixels>,
    workspace: &WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(shown) = workspace.upgrade() else {
        return;
    };
    let place = button + point(px(0.), px(MENU_GAP));
    let floating = shown.read(cx).floating_menu().clone();
    floating.update(cx, |floating, cx| {
        let order = AppStore::state(cx).search_order;
        let menu = |menu, _: &mut App| options_menu(menu, order, workspace);
        floating.show(menu, place, window, cx);
    });
}

/// Where the last word of the query starts.
fn last_word(query: &str) -> usize {
    let mut letters = query.char_indices();
    let space = letters.rfind(|(_, letter)| letter.is_whitespace());
    space.map_or(0, |(at, space)| at + space.len_utf8())
}

/// The tags or folders that complete the filter at the end of the query. None when it is complete.
fn suggest(query: &str, index: &search::Snapshot) -> Vec<TextRow> {
    let start = last_word(query);
    let Some((key, typed)) = query[start..].split_once(':') else {
        return Vec::new();
    };
    let is_tag = key.eq_ignore_ascii_case(FilterKey::Tag.name());
    if !is_tag && !key.eq_ignore_ascii_case(FilterKey::Path.name()) {
        return Vec::new();
    }
    let typed = typed.trim_start_matches(['#', '/', '"']).to_lowercase();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for note in index.notes() {
        if is_tag {
            for tag in note.tags() {
                *counts.entry(tag).or_default() += 1;
            }
        } else {
            let folders = note.path.match_indices('/').map(|(at, _)| &note.path[..at]);
            for folder in folders {
                *counts.entry(folder).or_default() += 1;
            }
        }
    }
    let mut found: Vec<_> = counts.into_iter().collect();
    found.retain(|(name, _)| name.to_lowercase().contains(&typed));
    if found.iter().any(|(name, _)| name.to_lowercase() == typed) {
        return Vec::new();
    }
    found.sort_by_key(|(name, count)| {
        let is_start = name.to_lowercase().starts_with(&typed);
        (!is_start, std::cmp::Reverse(*count))
    });
    found.truncate(MOST_SUGGESTIONS);
    let before = &query[..start];
    let rows = found.into_iter().map(|(name, count)| {
        let value = if name.contains(char::is_whitespace) {
            format!("\"{name}\"")
        } else {
            name.to_owned()
        };
        TextRow::Filter {
            name: if is_tag {
                format!("#{name}")
            } else {
                name.to_owned()
            },
            query: format!("{before}{key}:{value} "),
            count,
        }
    });
    rows.collect()
}

fn count_of(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn quiet(text: impl Into<SharedString>) -> Label {
    Label::new(text).size(LabelSize::Small).tone(Tone::Muted)
}

impl PickerDelegate for TextDelegate {
    type Match = TextRow;

    fn placeholder(&self) -> SharedString {
        "Search in all notes".into()
    }

    fn empty_text(&self, query: &str, cx: &App) -> SharedString {
        let waiting = self.index.read(cx).waiting();
        if waiting > 0 {
            return format!("{waiting} notes are not indexed yet").into();
        }
        if query.trim().is_empty() {
            return "Your last searches will be here".into();
        }
        match split_open_filter(query) {
            (_, Some(FilterKey::Path)) => "There are no folders",
            (_, Some(FilterKey::File)) => "Type a part of the name",
            (_, Some(FilterKey::Tag)) => "No note has a tag",
            (_, None) => "No note has this text",
        }
        .into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<TextRow>> {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        if self.query != query {
            self.query.clone_from(&query);
            self.collapsed.clear();
        }
        let cancel = self.cancel.clone();
        let index = self.index.read(cx).snapshot().clone();
        let vault = self.vault.clone();
        let collapsed = self.collapsed.clone();
        let order = AppStore::state(cx).search_order;
        cx.background_spawn(async move {
            if query.trim().is_empty() {
                let history = read_history(&vault).unwrap_or_else(|error| {
                    log::warn!("the last searches are not known: {error}");
                    Vec::new()
                });
                let recent = history.into_iter().enumerate();
                let recent = recent.map(|(place, query)| TextRow::Recent {
                    query,
                    is_first: place == 0,
                });
                return recent.collect();
            }
            let mut rows = suggest(&query, &index);
            if query.len() - last_word(&query) >= SHORTEST_KEY {
                rows.extend(filters(&query));
            }
            let (complete, _) = split_open_filter(&query);
            for note in find(complete, &index, &vault, MOST_NOTES, order, &cancel) {
                let note = Arc::new(note);
                let is_collapsed = collapsed.contains(&note.path);
                rows.push(TextRow::Note {
                    note: note.clone(),
                    is_collapsed,
                });
                let places = 0..note.places.len();
                let places = places.filter(|_| !is_collapsed);
                rows.extend(places.map(|index| TextRow::Place {
                    note: note.clone(),
                    index,
                }));
            }
            rows
        })
    }

    fn row_kind(&self) -> ListRowKind {
        ListRowKind::SearchResult
    }

    fn note(&self, row: &TextRow) -> Option<(VaultPath, usize)> {
        match row {
            TextRow::Note { note, .. } => Some((note.path.clone(), 0)),
            TextRow::Place { note, index } => {
                let range = note.places[*index].range.as_ref();
                Some((note.path.clone(), range.map_or(0, |range| range.start)))
            }
            _ => None,
        }
    }

    fn heading(&self, row: &TextRow) -> Option<SharedString> {
        match row {
            TextRow::Recent { is_first: true, .. } => Some("Recent".into()),
            _ => None,
        }
    }

    fn row(&self, index: usize, row: &TextRow) -> ListRow {
        match row {
            TextRow::Key { key, .. } => {
                let (icon, label) = icon_and_label(*key);
                ListRow::new(index, format!("{}:", key.name()))
                    .icon(icon)
                    .end(quiet(label))
            }
            TextRow::Recent { query, .. } => {
                ListRow::new(index, query.clone()).icon(IconName::History)
            }
            TextRow::Filter { name, count, .. } => ListRow::new(index, name.clone())
                .icon(if name.starts_with('#') {
                    IconName::Tag
                } else {
                    IconName::Folder
                })
                .end(quiet(count.to_string())),
            TextRow::Note { note, is_collapsed } => {
                let folder = note.path.parent().filter(|folder| !folder.is_root());
                let folder = folder.map(|folder| folder.name().to_owned());
                let count = (note.count > 0).then(|| quiet(note.count.to_string()));
                let toggle = (!note.places.is_empty())
                    .then(|| self.collapse_button(index, note, *is_collapsed));
                ListRow::new(index, title(&note.path).to_owned())
                    .strong()
                    .start(
                        div()
                            .flex_none()
                            .w(rems_from_px(TOGGLE_WIDTH))
                            .children(toggle),
                    )
                    .highlights(note.marked_title.clone())
                    .detail(folder.unwrap_or_default(), Vec::new())
                    .detail_beside()
                    .end(div().flex_none().children(count))
            }
            TextRow::Place { note, index: place } => {
                let snippet = &note.places[*place].snippet;
                let (text, highlights) = snippet.from_near_match();
                ListRow::new(index, text)
                    .highlights(highlights)
                    .indented()
                    .wrapped()
            }
        }
    }

    fn summary(&self, rows: &[TextRow]) -> Option<String> {
        let notes = rows.iter().filter_map(TextRow::note).count();
        if notes == 0 {
            return None;
        }
        let found = rows.iter().filter_map(TextRow::note);
        let matches: usize = found.map(|note| note.count).sum();
        let mut text = count_of(notes, "note", "notes");
        if notes == MOST_NOTES {
            text = format!("the first {text}");
        }
        if matches > 0 {
            text = format!("{} in {text}", count_of(matches, "match", "matches"));
        }
        Some(text)
    }

    /// The button with the filters and the orders.
    fn beside_field(&self, cx: &App) -> Option<AnyElement> {
        let order = AppStore::state(cx).search_order;
        let label = "Filter and Sort";
        let button = Button::icon_only("search-options", IconName::ListFilter, label)
            .tooltip(Tooltip::new(label).action(Box::new(FilterSearch)))
            .pressed(!order.is_default());
        let workspace = self.workspace.clone();
        let menu = Popover::menu(button, move |menu, _, _| {
            options_menu(menu, order, &workspace)
        });
        let (workspace, opens) = (self.workspace.clone(), self.opens_options.clone());
        let button = div()
            .flex_none()
            .on_children_prepainted(move |children, window, cx| {
                let Some(button) = children.first().filter(|_| opens.take()) else {
                    return;
                };
                let place = button.bottom_left();
                let workspace = workspace.clone();
                window.defer(cx, move |window, cx| {
                    show_options_at(place, &workspace, window, cx);
                });
            })
            .child(menu);
        Some(button.into_any_element())
    }

    fn key_context(&self) -> &'static str {
        "Picker VaultSearch"
    }

    /// How much was found, and a button that hides or shows the places of all notes.
    fn header(&self, rows: &[TextRow], _: &App) -> Option<AnyElement> {
        let text = self.summary(rows)?;
        let has_matches = rows
            .iter()
            .filter_map(TextRow::note)
            .any(|note| note.count > 0);
        let has_places = rows.iter().any(|row| matches!(row, TextRow::Place { .. }));
        let label = if has_places {
            "Collapse All"
        } else {
            "Expand All"
        };
        let workspace = self.workspace.clone();
        let toggle = Button::icon_only("toggle-places", IconName::ListTree, label)
            .size(ControlSize::Small)
            .on_click(move |_, window, cx| {
                let workspace = workspace.upgrade();
                let panel = workspace.and_then(|workspace| workspace.read(cx).panel());
                if let Some(panel) = panel {
                    panel.update(cx, |panel: &mut VaultSearch, cx| {
                        panel.collapse_all(has_places, window, cx);
                    });
                }
            });
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .pl(rems_from_px(10.))
            .child(quiet(text))
            .children(has_matches.then_some(toggle));
        Some(header.into_any_element())
    }

    fn chips(&self) -> Option<FindChips> {
        Some(|query| {
            let query = Query::parse(query);
            let filters = query.tokens().iter();
            let filters = filters.filter(|token| matches!(token.kind, TokenKind::Filter(_)));
            filters.map(|token| token.range.clone()).collect()
        })
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| workspace.leave_panel(window, cx))
            .ok();
    }

    fn choose(&mut self, row: &TextRow, window: &mut Window, cx: &mut App) {
        self.open(row, false, window, cx);
    }

    fn choose_aside(&mut self, row: &TextRow, window: &mut Window, cx: &mut App) {
        self.open(row, true, window, cx);
    }
}

impl TextDelegate {
    fn collapse_button(
        &self,
        index: usize,
        note: &FoundNote,
        is_collapsed: bool,
    ) -> impl IntoElement + use<> {
        let (icon, label) = if is_collapsed {
            (IconName::ChevronRight, "Show Matches")
        } else {
            (IconName::ChevronDown, "Hide Matches")
        };
        let (workspace, path) = (self.workspace.clone(), note.path.clone());
        Button::icon_only(("places", index), icon, label)
            .size(ControlSize::Small)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let workspace = workspace.upgrade();
                let panel = workspace.and_then(|workspace| workspace.read(cx).panel());
                if let Some(panel) = panel {
                    panel.update(cx, |panel: &mut VaultSearch, cx| {
                        panel.toggle_places(&path, window, cx);
                    });
                }
            })
    }
}
