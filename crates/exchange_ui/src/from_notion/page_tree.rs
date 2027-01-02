//! The pages and databases that a key reaches, for the person to choose from.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Toggled, Window, div, uniform_list,
};
use language::tr;
use notion_client::{Choice, Id, Item, ItemKind, Parent, Root};
use sync_ui::{TreeRow, dialog};
use ui::{Button, ControlSize, IconName, TextField, TextFieldEvent, ThemeContext, rems_from_px};

const PADDING: f32 = 4.;
const MOST_ROWS: usize = 8;
const MOST_FOUND: usize = 200;
/// How many requests go in a minute. Each page needs one at least.
const PACE: usize = 180;

pub(super) struct PageTree {
    /// Each page comes before those inside of it.
    nodes: Vec<Node>,
    excluded: HashSet<usize>,
    open: HashSet<usize>,
    query: Entity<TextField>,
    rows: Arc<[Row]>,
    _query_events: Subscription,
}

struct Node {
    item: Item,
    title: SharedString,
    parent: Option<usize>,
    depth: usize,
    /// Where those inside of it end.
    end: usize,
}

#[derive(Clone, Copy)]
enum Row {
    All,
    Node {
        index: usize,
        /// In the results of a search, which have no depth.
        is_found: bool,
    },
}

impl Node {
    fn is_database(&self) -> bool {
        matches!(self.item.kind, ItemKind::Database { .. })
    }
}

pub(super) struct ChoiceChanged;

impl EventEmitter<ChoiceChanged> for PageTree {}

/// Puts each item below the one that it is in.
fn arranged(mut items: Vec<Item>) -> Vec<Node> {
    items.sort_by_cached_key(|item| (item.title.to_lowercase(), item.id.clone()));
    let index: HashMap<_, _> = items
        .iter()
        .enumerate()
        .map(|(index, item)| (item.id.clone(), index))
        .collect();
    let mut inside: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for (number, item) in items.iter().enumerate() {
        let parent = match &item.parent {
            Parent::Page(parent) | Parent::Database(parent) => index.get(parent).copied(),
            Parent::Workspace | Parent::Block(_) | Parent::Unknown => None,
        };
        inside.entry(parent).or_default().push(number);
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(items.len());
    let mut left: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    let top = inside.remove(&None).unwrap_or_default();
    let mut next: Vec<_> = top.into_iter().rev().map(|item| (item, None)).collect();
    while let Some((number, parent)) = next.pop() {
        let Some(item) = left[number].take() else {
            continue;
        };
        let place = nodes.len();
        let title = match (&*item.title, &item.kind) {
            ("", ItemKind::Page) => tr!("Untitled").into(),
            ("", ItemKind::Database { .. }) => tr!("Untitled Database").into(),
            (title, _) => title.to_owned().into(),
        };
        let depth = parent.map_or(0, |parent: usize| nodes[parent].depth + 1);
        nodes.push(Node {
            item,
            title,
            parent,
            depth,
            end: place + 1,
        });
        let children = inside.remove(&Some(number)).unwrap_or_default();
        next.extend(children.into_iter().rev().map(|child| (child, Some(place))));
    }
    for place in (0..nodes.len()).rev() {
        if let Some(parent) = nodes[place].parent {
            nodes[parent].end = nodes[parent].end.max(nodes[place].end);
        }
    }
    nodes
}

impl PageTree {
    pub(super) fn new(items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            TextField::search(tr!("Find a page"), window, cx).placeholder(tr!("Find a page"))
        });
        let events = cx.subscribe(&query, |this, _, event, cx| {
            if *event == TextFieldEvent::Changed {
                this.arrange(cx);
            }
        });
        let mut this = Self {
            nodes: arranged(items),
            excluded: HashSet::new(),
            open: HashSet::new(),
            query,
            rows: Arc::default(),
            _query_events: events,
        };
        this.arrange(cx);
        this
    }

    /// What the person marked. Nothing when that is nothing.
    pub(super) fn choice(&self) -> Option<Choice> {
        let is_chosen = |index: &usize| !self.excluded.contains(index);
        let mut roots: Vec<Root> = Vec::new();
        let mut databases = HashSet::new();
        for (index, node) in self.nodes.iter().enumerate() {
            // The rows of a chosen database come with it. Pages inside of a page do too, but naming
            // them costs nothing, and brings also one that its parent does not show.
            let parent = node.parent.filter(|parent| is_chosen(parent));
            let is_row = parent.is_some_and(|parent| self.nodes[parent].is_database());
            if !is_chosen(&index) || is_row {
                continue;
            }
            match &node.item.kind {
                ItemKind::Page => roots.push(Root::Page(node.item.id.clone())),
                // It can have more than one table.
                ItemKind::Database { database } if databases.insert(database) => {
                    roots.push(Root::Database(database.clone()));
                }
                ItemKind::Database { .. } => {}
            }
        }
        let excluded = self.excluded.iter();
        let excluded: BTreeSet<Id> = excluded
            .map(|index| self.nodes[*index].item.id.clone())
            .collect();
        (!roots.is_empty()).then_some(Choice { roots, excluded })
    }

    pub(super) fn summary(&self) -> String {
        let chosen = self.nodes.iter().enumerate();
        let chosen = chosen.filter(|(index, _)| !self.excluded.contains(index));
        let (databases, pages): (Vec<_>, Vec<_>) = chosen.partition(|(_, node)| node.is_database());
        if databases.is_empty() && pages.is_empty() {
            return tr!("Choose at least one page.").to_string();
        }
        let chosen = {
            let count = pages.len();
            tr!(count, one: "{count} page", other: "{count} pages")
        };
        let chosen = match databases.len() {
            0 => chosen,
            count => {
                let databases = tr!(count, one: "{count} database", other: "{count} databases");
                tr!("{pages} and {databases}", pages = chosen)
            }
        };
        let minutes = (pages.len() + databases.len()).div_ceil(PACE);
        let time = {
            let count = minutes;
            tr!(count, one: "{count} minute", other: "{count} minutes")
        };
        tr!(
            "{chosen}. Notion allows {pace} requests a minute, so this takes at least {time}, \
             and longer with files or long pages.",
            pace = PACE
        )
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text(cx).trim().to_lowercase();
        let mut rows = Vec::new();
        if query.is_empty() {
            rows.push(Row::All);
            let mut index = 0;
            while let Some(node) = self.nodes.get(index) {
                rows.push(Row::Node {
                    index,
                    is_found: false,
                });
                index = match self.open.contains(&index) {
                    true => index + 1,
                    false => node.end,
                };
            }
        } else {
            let nodes = self.nodes.iter().enumerate();
            let found = nodes.filter(|(_, node)| node.title.to_lowercase().contains(&query));
            let found = found.map(|(index, _)| Row::Node {
                index,
                is_found: true,
            });
            rows.extend(found.take(MOST_FOUND));
        }
        self.rows = rows.into();
        cx.notify();
    }

    fn state(&self, range: Range<usize>) -> Toggled {
        let excluded = range.clone();
        let excluded = excluded.filter(|index| self.excluded.contains(index));
        match excluded.count() {
            0 => Toggled::True,
            count if count == range.len() => Toggled::False,
            _ => Toggled::Mixed,
        }
    }

    fn toggle(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        match self.state(range.clone()) {
            Toggled::True => self.excluded.extend(range),
            Toggled::False | Toggled::Mixed => {
                self.excluded.retain(|index| !range.contains(index));
            }
        }
        cx.emit(ChoiceChanged);
        cx.notify();
    }

    fn row(&self, row: Row, cx: &Context<Self>) -> AnyElement {
        let (index, is_found) = match row {
            Row::All => {
                let all = 0..self.nodes.len();
                return TreeRow {
                    id: "notion.all-pages".to_owned(),
                    label: tr!("Everything Shared").into(),
                    icon: IconName::Book,
                    state: self.state(all.clone()),
                    is_locked: false,
                    depth: 0,
                    arrow: None,
                    end: None,
                }
                .draw(
                    dialog::press(cx, move |this: &mut Self, _, cx| {
                        this.toggle(all.clone(), cx);
                    }),
                    cx,
                );
            }
            Row::Node { index, is_found } => (index, is_found),
        };
        let node = &self.nodes[index];
        let range = index..node.end;
        let inside = range.len() - 1;
        let arrow = (!is_found).then(|| {
            let place = div().w(rems_from_px(TreeRow::ARROW)).flex_none();
            if inside == 0 {
                return place;
            }
            let title = &node.title;
            let (icon, does) = match self.open.contains(&index) {
                true => (IconName::DisclosureDown, tr!("Close {title}")),
                false => (IconName::DisclosureRight, tr!("Open {title}")),
            };
            let id = format!("notion.open-{index}");
            place.child(
                Button::icon_only(id, icon, does)
                    .size(ControlSize::Small)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.open.remove(&index) {
                            this.open.insert(index);
                        }
                        this.arrange(cx);
                    })),
            )
        });
        let place = node.parent.filter(|_| is_found);
        let place = place.map(|parent| tr!("In {nodes}", nodes = self.nodes[parent].title).into());
        TreeRow {
            id: format!("notion.page-{index}"),
            label: node.title.clone(),
            icon: match node.item.kind {
                ItemKind::Page => IconName::File,
                ItemKind::Database { .. } => IconName::Table,
            },
            state: self.state(range.clone()),
            is_locked: false,
            depth: if is_found { 0 } else { node.depth + 1 },
            arrow,
            end: place.or_else(|| (inside > 0).then(|| inside.to_string().into())),
        }
        .draw(
            dialog::press(cx, move |this: &mut Self, _, cx| {
                this.toggle(range.clone(), cx);
            }),
            cx,
        )
    }

    fn visible_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = Arc::clone(&self.rows);
        let rows = rows.get(range).unwrap_or_default().iter();
        rows.map(|row| self.row(*row, cx)).collect()
    }
}

impl Render for PageTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let height = rems_from_px(TreeRow::HEIGHT * MOST_ROWS as f32 + PADDING * 2.);
        let list = match self.rows.is_empty() {
            true => dialog::note(tr!("No page has this name."), cx)
                .h(height)
                .p(rems_from_px(10.))
                .into_any_element(),
            false => uniform_list(
                "notion.pages",
                self.rows.len(),
                cx.processor(Self::visible_rows),
            )
            .h(height)
            .py(rems_from_px(PADDING))
            .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(self.query.clone())
            .child(
                div()
                    .debug_selector(|| "notion.pages".to_owned())
                    .rounded(rems_from_px(8.))
                    .border_1()
                    .border_color(colors.settings_group_border)
                    .bg(colors.settings_group)
                    .overflow_hidden()
                    .child(list),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_stands_before_those_inside_of_it() {
        let id = |number: u32| Id::parse(&format!("{number:032x}")).unwrap();
        let item = |number, title: &str, parent| Item {
            id: id(number),
            kind: ItemKind::Page,
            title: title.to_owned(),
            parent,
        };
        let nodes = arranged(vec![
            item(1, "b", Parent::Workspace),
            item(2, "d", Parent::Page(id(3))),
            item(3, "c", Parent::Page(id(1))),
            item(4, "a", Parent::Page(id(9))),
            item(5, "e", Parent::Page(id(1))),
        ]);
        let shape: Vec<_> = nodes
            .iter()
            .map(|node| (&*node.title, node.depth, node.end))
            .collect();
        let expected = [
            ("a", 0, 1),
            ("b", 0, 5),
            ("c", 1, 4),
            ("d", 2, 4),
            ("e", 1, 5),
        ];
        assert_eq!(shape, expected);
    }
}
