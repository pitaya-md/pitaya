use std::{collections::BTreeSet, sync::Arc};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window,
    div,
};
use language::tr;
use live_index::{Answered, IndexQuery, LiveIndex};
use notes_index::{TagNode, TagTree};
use row_list::{FilterChanged, FilteredList, Row, RowList, RowListEvent, RowPlace};
use serde_json::{Value, json};
use ui::{ContextMenu, IconName, Label, LabelSize, ListRow, Tone, rems_from_px};
use workspace::{ActiveItem, OpenPanel, Panel, PanelEvent, PanelKind, Side, Workspace};

use crate::{
    tag_edit::renamed,
    tag_menu::tag_menu,
    tag_page::{TagPage, open_tag},
    vault_tags::{TagRenamed, VaultTags, dot},
};

const INDENT: f32 = 16.;

/// The tags of the vault as a tree, the most used first.
pub struct TagsPanel {
    workspace: WeakEntity<Workspace>,
    tree: Entity<IndexQuery<Arc<TagTree>>>,
    tags: Entity<VaultTags>,
    expanded: BTreeSet<String>,
    active: Option<String>,
    /// A tag with a new name, to select as soon as its row is there.
    to_select: Option<SharedString>,
    filtered: Entity<FilteredList<TagRow>>,
    _subscriptions: [Subscription; 6],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagRow {
    /// The whole tag, without `#`.
    pub tag: SharedString,
    /// Its last part.
    pub name: SharedString,
    pub count: usize,
    pub depth: u16,
    /// `None` when no tag is below it.
    pub is_expanded: Option<bool>,
    pub is_active: bool,
    pub color: Option<Hsla>,
}

impl Row for TagRow {
    type Key = SharedString;

    fn key(&self) -> Option<SharedString> {
        Some(self.tag.clone())
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let count = Label::new(self.count.to_string())
            .size(LabelSize::Small)
            .tone(Tone::Muted);
        let chevron = self.is_expanded.map(|is_expanded| {
            let chevron = place.chevron(Some(is_expanded), cx);
            div().h(ListRow::height(false, cx)).child(chevron)
        });
        let row = place
            .list_row(self.name.clone())
            .selected(self.is_active || place.is_selected)
            .end(
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(6.))
                    .children(chevron)
                    .children(self.color.map(dot))
                    .child(count),
            );
        div()
            .flex()
            .size_full()
            .pl(rems_from_px(INDENT * f32::from(self.depth)))
            .child(div().flex_1().min_w_0().child(row))
            .into_any_element()
    }
}

impl TagsPanel {
    pub const ID: &'static str = "tags";

    pub(crate) fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(Self::ID, tr!("Tags"), IconName::Tag, Side::Left, open)
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let index = LiveIndex::of(&request.vault, cx);
        let tree =
            cx.new(|cx| IndexQuery::new(&index, |notes| Arc::new(notes.tag_tree().clone()), cx));
        let tags = VaultTags::of(&request.vault, cx);
        let list = cx.new(|cx| RowList::new(tr!("Tags"), cx));
        let filtered = cx.new(|cx| FilteredList::new(tr!("Filter Tags"), list.clone(), window, cx));
        let expanded = request.state["expanded"].as_array().into_iter().flatten();
        let expanded = expanded.filter_map(|tag| tag.as_str().map(str::to_owned));
        Self {
            workspace: request.workspace,
            expanded: expanded.collect(),
            active: None,
            to_select: None,
            _subscriptions: [
                cx.observe(&tree, |_, _, cx| cx.notify()),
                cx.subscribe(&tree, |this, _, _: &Answered, cx| this.show_rows(cx)),
                cx.observe(&tags, |this, _, cx| this.show_rows(cx)),
                cx.subscribe(&tags, |this, _, renamed: &TagRenamed, cx| {
                    this.follow(renamed, cx);
                }),
                cx.subscribe(&filtered, |this, _, _: &FilterChanged, cx| {
                    this.to_select = None;
                    this.show_rows(cx);
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    this.handle(event, window, cx);
                }),
            ],
            tree,
            tags,
            filtered,
        }
    }

    pub fn rows(&self, cx: &App) -> Vec<TagRow> {
        self.filtered.read(cx).list().read(cx).rows().to_vec()
    }

    fn show_rows(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.read(cx).latest().cloned() else {
            return;
        };
        let query = self.filtered.read(cx).query(cx);
        let query = query.trim_start_matches('#');
        let mut rows = Vec::new();
        let tags = self.tags.read(cx);
        for root in &tree.roots {
            self.add_rows(root, 0, query, tags, &mut rows);
        }
        let empty_text = match query {
            "" => tr!("No note has a tag yet"),
            _ => tr!("No tag has this name"),
        };
        let list = self.filtered.read(cx).list().clone();
        let has_row = |tag: &SharedString| rows.iter().any(|row| row.tag == *tag);
        let to_select = self.to_select.take_if(|tag| has_row(tag));
        list.update(cx, |list, cx| {
            list.set_rows(rows, empty_text, cx);
            if let Some(tag) = to_select {
                list.select_key(&tag, cx);
            }
        });
    }

    /// Adds a tag, and what is below it when that shows. A filter opens every tag, and keeps those
    /// that lead to a match.
    fn add_rows(
        &self,
        node: &TagNode,
        depth: u16,
        query: &str,
        tags: &VaultTags,
        rows: &mut Vec<TagRow>,
    ) -> bool {
        let is_filtered = !query.is_empty();
        let is_open = is_filtered || self.expanded.contains(&node.tag);
        let place = rows.len();
        rows.push(TagRow {
            tag: node.tag.clone().into(),
            name: node.name().to_owned().into(),
            count: node.count,
            depth,
            is_expanded: (!node.children.is_empty()).then_some(is_open),
            is_active: self.active.as_ref() == Some(&node.tag),
            color: tags.color(&node.tag),
        });
        let mut is_match = node.tag.contains(query);
        if is_open {
            for child in &node.children {
                is_match |= self.add_rows(child, depth + 1, query, tags, rows);
            }
        }
        if !is_match {
            rows.truncate(place);
        } else if is_filtered && rows.len() == place + 1 {
            rows[place].is_expanded = None;
        }
        is_match
    }

    /// Keeps open what was open under the old name, and selects the tag under the new one.
    fn follow(&mut self, change: &TagRenamed, cx: &mut Context<Self>) {
        let expanded = std::mem::take(&mut self.expanded).into_iter();
        let expanded = expanded.map(|tag| renamed(&tag, &change.from, &change.to).unwrap_or(tag));
        self.expanded = expanded.collect();
        self.to_select = Some(change.to.clone().into());
        cx.emit(PanelEvent::StateChanged);
        self.show_rows(cx);
    }

    fn expand(&mut self, tag: &str, is_expanded: bool, cx: &mut Context<Self>) {
        let has_changed = match is_expanded {
            true => self.expanded.insert(tag.to_owned()),
            false => self.expanded.remove(tag),
        };
        if has_changed {
            cx.emit(PanelEvent::StateChanged);
            self.show_rows(cx);
        }
    }

    fn handle(
        &mut self,
        event: &RowListEvent<TagRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.to_select = None;
        match event {
            RowListEvent::Opened(row) => {
                self.workspace
                    .update(cx, |workspace, cx| {
                        open_tag(&row.tag, workspace, window, cx);
                    })
                    .ok();
            }
            RowListEvent::Toggled(row) => {
                if let Some(is_expanded) = row.is_expanded {
                    self.expand(&row.tag, !is_expanded, cx);
                }
            }
            RowListEvent::Expanded(row) if row.is_expanded.is_some() => {
                self.expand(&row.tag, true, cx);
            }
            RowListEvent::Collapsed(row) if row.is_expanded == Some(true) => {
                self.expand(&row.tag, false, cx);
            }
            RowListEvent::Collapsed(row) => {
                if let Some((parent, _)) = row.tag.rsplit_once('/') {
                    let parent = SharedString::from(parent.to_owned());
                    let list = self.filtered.read(cx).list().clone();
                    list.update(cx, |list, cx| list.select_key(&parent, cx));
                }
            }
            RowListEvent::Left => {
                self.workspace
                    .update(cx, |workspace, cx| workspace.leave_panel(window, cx))
                    .ok();
            }
            _ => {}
        }
    }
}

impl EventEmitter<PanelEvent> for TagsPanel {}

impl Focusable for TagsPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.filtered.focus_handle(cx)
    }
}

impl Panel for TagsPanel {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = active.filter(|active| *active.location.kind == *TagPage::ID);
        let tag = page.and_then(|page| page.location.state["tag"].as_str());
        self.active = tag.map(str::to_owned);
        self.show_rows(cx);
    }

    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filtered
            .update(cx, |filtered, cx| filtered.focus_field(window, cx));
    }

    fn state(&self, _: &App) -> Value {
        json!({ "expanded": self.expanded })
    }
}

impl Render for TagsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tree.update(cx, |tree, cx| tree.refresh(cx));
        let (filtered, workspace) = (self.filtered.clone(), self.workspace.clone());
        let menu = ContextMenu::new("tag-menu", move |menu, _, cx| {
            let list = filtered.read(cx).list().read(cx);
            match list.selected().map(|row| row.tag.clone()) {
                Some(tag) => tag_menu(menu, &tag, &workspace, cx),
                None => menu,
            }
        });
        let list = menu.size_full().child(self.filtered.clone());
        div().size_full().pt(rems_from_px(6.)).child(list)
    }
}
