use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use editor::actions::SelectAll;
use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, ClickEvent, Context, Div, DragMoveEvent, Entity,
    EntityId, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, Role,
    ScrollStrategy, SharedString, SpringConfig, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Task, UniformList, UniformListDecoration, UniformListScrollHandle,
    Window, div, point, prelude::FluentBuilder, px, size, uniform_list,
};
use language::tr;
use rustc_hash::FxHashSet;
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::tree_motion::{Below, Motion, held_by};
use crate::tree_pile::{MOST_CARDS, Pile};
use crate::tree_selection::{Marks, TypedName};
use crate::tree_slides::{MOVE, Slides};
use crate::{
    ActiveTheme, Cancel, Collapse, Confirm, ControlStyle, Expand, ExtendToFirst, ExtendToLast,
    ExtendToNext, ExtendToPrevious, Icon, IconSize, Label, Scrollbar, SelectFirst, SelectLast,
    SelectNext, SelectPrevious, Spring, ThemeContext, TreeArrow, TreeIcon, TypeOrConfirm, actions,
    rems_from_px, spring,
};

pub(crate) struct Styles {
    rest: ControlStyle,
    /// A node that can hold others.
    folder: ControlStyle,
    active: ControlStyle,
    /// A node that the user selected with others.
    marked: ControlStyle,
    drop_target: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let style = StyleRefinement::default;
        let radius = theme.metrics.row_radius;
        let rest = |hook| {
            ControlStyle::new(style().rounded(radius).text_color(colors.text_secondary))
                .hover(style().bg(colors.fill_quiet).text_color(colors.text))
                .active(style().bg(colors.fill_quiet_strong))
                .hook(hook, theme)
                .focus_ring(theme)
        };
        let file = rest(Hook::FileTreeItem);
        Self {
            folder: rest(Hook::FileTreeFolder),
            active: ControlStyle::new(
                style()
                    .rounded(radius)
                    .bg(colors.fill_selected)
                    .text_color(colors.text)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .selected_hook(Hook::ActiveFileTreeItem, &file, theme)
            .outlined_on_picture(theme)
            .focus_ring(theme),
            marked: ControlStyle::new(
                style()
                    .rounded(radius)
                    .bg(colors.text.opacity(0.11))
                    .text_color(colors.text),
            )
            .focus_ring(theme),
            rest: file,
            drop_target: ControlStyle::new(
                style()
                    .rounded(radius)
                    .bg(colors.accent.opacity(0.18))
                    .text_color(colors.text),
            ),
        }
    }
}

/// One visible row of a [`Tree`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    /// Unique in the tree, and the same after the tree changes.
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Option<TreeIcon>,
    /// How many nodes hold this one.
    pub depth: usize,
    /// `None` for a node that never holds others.
    pub is_expanded: Option<bool>,
    /// Whether the node opens as a page although it holds others, such as a database. It takes what
    /// the user drops on it, and has no arrow.
    pub is_page: bool,
}

impl TreeNode {
    fn holds_others(&self) -> bool {
        self.is_page || self.is_expanded.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    /// The user opens a node that never holds others, or a [page](TreeNode::is_page).
    Open { id: SharedString, in_new_tab: bool },
    /// The user shows or hides what a node holds. The owner answers with new rows.
    Toggle { id: SharedString, is_expanded: bool },
    /// The user drops nodes on another place in a [`movable`](Tree::movable) tree. `to` is the
    /// node that shall hold them, or `None` for the top level. The owner answers with new rows.
    Move {
        ids: Vec<SharedString>,
        to: Option<SharedString>,
    },
}

/// What a row of a [`movable`](Tree::movable) tree is while the user drags it. Any element takes
/// it with `on_drop::<DraggedNode>`. When the user selected it with others, they go along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedNode {
    pub tree: EntityId,
    pub id: SharedString,
    pub label: SharedString,
}

/// Where a dragged node goes when the user lets go of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DropTarget {
    Root,
    Node(SharedString),
}

struct Hover {
    /// The row under the pointer.
    over: Option<SharedString>,
    target: Option<DropTarget>,
    _open: Option<Task<()>>,
}

/// A view in the place of a row's label.
struct Edit {
    id: SharedString,
    view: AnyView,
    focus: FocusHandle,
}

/// Where the cursor was when its node went away.
struct Gap {
    id: SharedString,
    index: usize,
}

const ROW_PADDING: Pixels = px(10.0);
const INDENT: Pixels = px(16.0);
const COLUMN_WIDTH: Pixels = px(16.0);
const COLUMN_GAP: Pixels = px(4.0);
/// How large an icon is next to text of size 1.
const ICON_SCALE: f32 = 16.0 / 13.0;

/// The room before the labels, which every row of a tree has, so that the labels of one level are in
/// line with an icon or without one.
#[derive(Clone, Copy, Default)]
struct Columns {
    /// For the arrow, or for the icon of a node that has no arrow.
    first: bool,
    /// For the icons, where a theme has one for folders, which stands beside the arrow.
    icons: bool,
}

impl Columns {
    fn width(self, cx: &App) -> Pixels {
        column_width(cx.theme()) * (usize::from(self.first) + usize::from(self.icons))
    }
}

/// Where the label of a row starts.
fn label_left(node: &TreeNode, columns: Columns, cx: &App) -> Pixels {
    let metrics = &cx.theme().metrics;
    metrics.scaled(ROW_PADDING) + metrics.scaled(INDENT) * node.depth + columns.width(cx)
}

fn column_width(theme: &ActiveTheme) -> Pixels {
    let scaled = |size| theme.metrics.scaled(size);
    scaled(COLUMN_WIDTH).max(icon_size(theme)) + scaled(COLUMN_GAP)
}

fn node_icon(node: &TreeNode, cx: &App) -> Option<Icon> {
    node.icon.as_ref()?.icon(node.is_expanded == Some(true), cx)
}

fn icon_size(theme: &ActiveTheme) -> Pixels {
    theme.sidebar_row.text_size * ICON_SCALE
}

const RING: SpringConfig = spring(0.16, 0.);
const GLOW: SpringConfig = spring(0.14, 0.);

/// The light on the rows of the folder that takes what the user drags, in rows.
struct Glow {
    top: Spring,
    height: Spring,
    share: Spring,
}

/// Rows of this tree under the pointer.
struct Drag {
    node: DraggedNode,
    pile: Entity<Pile>,
    grip: Point<Pixels>,
    position: Point<Pixels>,
    /// How far the rows go with each step while the pointer is near an edge.
    drift: Pixels,
    _drifting: Option<Task<()>>,
}

/// How near to an edge a dragged row scrolls the others.
const EDGE: f32 = 32.;
const MOST_DRIFT: f32 = 9.;
const DRIFT_PAUSE: Duration = Duration::from_millis(16);

/// How long a dragged node stays over a closed one until that opens, which is Finder's default.
const OPEN_DELAY: Duration = Duration::from_millis(500);

/// Where a node is among those with the same parent.
#[derive(Clone, Copy, Default)]
struct Place {
    position: usize,
    count: usize,
}

/// Rows as deep as wanted, of which only the visible ones are laid out.
///
/// The owner gives it the rows that are not inside a collapsed node, in order. It is one stop for
/// `tab`, and the arrow keys move its cursor. Inside a [`ContextMenu`](crate::ContextMenu) a right
/// click first moves the cursor, so that the menu is about the row at [`cursor`](Self::cursor), or
/// about none in the empty area. On one of several selected rows it is about all of them, which
/// [`selection`](Self::selection) tells.
pub struct Tree {
    label: SharedString,
    nodes: Arc<[TreeNode]>,
    places: Vec<Place>,
    has_arrows: bool,
    /// Whether a node has an icon in every theme.
    has_icons: bool,
    active: Option<SharedString>,
    cursor: Option<usize>,
    gap: Option<Gap>,
    marks: Marks,
    typed: TypedName,
    /// Nodes that are about to go elsewhere.
    dimmed: FxHashSet<SharedString>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    is_movable: bool,
    edit: Option<Edit>,
    hover: Option<Hover>,
    slides: Slides,
    /// Where the ring of the keyboard is, in rows. None while it does not show.
    ring: Option<Spring>,
    glow: Option<Glow>,
    last_frame: Option<Instant>,
    drag: Option<Drag>,
    /// The node that the user shows or hides, until the owner answers.
    toggled: Option<SharedString>,
    motion: Option<(Motion, Instant)>,
}

impl Tree {
    /// `label` names the tree to assistive technology.
    pub fn new(label: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            label: label.into(),
            nodes: Arc::default(),
            places: Vec::new(),
            has_arrows: false,
            has_icons: false,
            active: None,
            cursor: None,
            gap: None,
            marks: Marks::default(),
            typed: TypedName::default(),
            dimmed: FxHashSet::default(),
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            is_movable: false,
            edit: None,
            hover: None,
            slides: Slides::default(),
            ring: None,
            glow: None,
            last_frame: None,
            drag: None,
            toggled: None,
            motion: None,
        }
    }

    /// Lets the user drag rows into others, or to the top level by the empty area below them.
    ///
    /// A row that never holds others stands for the one that holds it. A closed one opens when a
    /// dragged row stays over it.
    pub fn movable(mut self) -> Self {
        self.is_movable = true;
        self
    }

    /// Replaces the rows. The cursor stays on its node. When that is gone the cursor is on none, so
    /// that no command is about another node, and the arrow keys go on from the same place.
    pub fn set_nodes(&mut self, nodes: Arc<[TreeNode]>, cx: &mut Context<Self>) {
        if let Some(index) = self.cursor
            && let Some(node) = self.nodes.get(index)
        {
            let id = node.id.clone();
            self.gap = Some(Gap { id, index });
        }
        let was = self.cursor;
        let gap = self.gap.as_ref();
        self.cursor = gap.and_then(|gap| nodes.iter().position(|node| node.id == gap.id));
        if self.cursor.is_some() {
            self.gap = None;
        }
        self.marks.keep_within(&nodes);
        self.places = places(&nodes);
        self.has_arrows = nodes.iter().any(|node| node.is_expanded.is_some());
        self.has_icons = nodes.iter().any(|node| {
            let icon = node.icon.as_ref();
            icon.is_some_and(|icon| !matches!(icon, TreeIcon::Folder | TreeIcon::Note))
        });
        if let (Some(ring), Some(was), Some(now)) = (&mut self.ring, was, self.cursor) {
            ring.shift(now as f32 - was as f32);
        }
        self.start_motion(&nodes, cx);
        match self.motion {
            Some(_) => self.slides = Slides::default(),
            None => {
                let in_sight = self.in_sight(cx);
                self.slides.follow(&self.nodes, &nodes, &in_sight);
                // While the tree is hidden the rows still arrive.
                let now = cx.background_executor().now();
                self.last_frame.get_or_insert(now);
            }
        }
        self.nodes = nodes;
        let edit = self.edit.take();
        self.edit = edit.filter(|edit| self.index_of(&edit.id).is_some());
        cx.notify();
    }

    fn start_motion(&mut self, nodes: &[TreeNode], cx: &App) {
        let before = self.motion.take();
        let Some(id) = &self.toggled else {
            return;
        };
        let before = before.as_ref().map(|(motion, _)| motion);
        let motion = Motion::between(id, &self.nodes, nodes, before);
        if motion.is_some() && !cx.reduce_motion() && self.edit.is_none() {
            let now = cx.background_executor().now();
            self.motion = motion.map(|motion| (motion, now));
        }
        self.toggled = None;
    }

    fn toggle(&mut self, id: SharedString, is_expanded: bool, cx: &mut Context<Self>) {
        self.toggled = Some(id.clone());
        cx.emit(TreeEvent::Toggle { id, is_expanded });
    }

    /// Gives nodes another id, such as after a rename, so that the cursor and the mark stay on them
    /// when the next nodes come.
    pub fn change_ids(&mut self, change: impl Fn(&SharedString) -> Option<SharedString>) {
        for node in Arc::make_mut(&mut self.nodes) {
            if let Some(id) = change(&node.id) {
                node.id = id;
            }
        }
        if let Some(active) = &mut self.active
            && let Some(id) = change(active)
        {
            *active = id;
        }
        self.marks.change_ids(&change);
        self.slides.change_ids(&change);
        let dimmed = std::mem::take(&mut self.dimmed).into_iter();
        self.dimmed = dimmed.map(|id| change(&id).unwrap_or(id)).collect();
    }

    /// Moves the cursor to the nearest node that stays, for when the user takes away the one that
    /// it is on, before or after the next nodes come.
    pub fn step_off(&mut self, is_leaving: impl Fn(&str) -> bool, cx: &mut Context<Self>) {
        let on_node = self
            .cursor
            .and_then(|index| Some((&self.nodes.get(index)?.id, index)));
        let was = on_node.or_else(|| self.gap.as_ref().map(|gap| (&gap.id, gap.index)));
        let Some((_, index)) = was.filter(|(id, _)| is_leaving(id)) else {
            return;
        };
        let stays = |index: &usize| !is_leaving(&self.nodes[*index].id);
        let next = (index..self.nodes.len()).find(stays);
        let nearest = next.or_else(|| (0..index.min(self.nodes.len())).rev().find(stays));
        if let Some(nearest) = nearest {
            self.move_cursor(nearest, cx);
        }
    }

    /// Marks the node that the app shows, and scrolls to it.
    pub fn set_active(&mut self, id: Option<SharedString>, cx: &mut Context<Self>) {
        if self.active == id {
            return;
        }
        self.active = id;
        self.marks.clear();
        let active = self.active.as_ref();
        if let Some(index) = self.nodes.iter().position(|node| Some(&node.id) == active) {
            self.move_cursor(index, cx);
        }
        cx.notify();
    }

    /// The node that the keyboard and the context menu are about.
    pub fn cursor(&self) -> Option<&TreeNode> {
        self.nodes.get(self.cursor?)
    }

    /// What a command for several nodes is about, in the order of the rows: those that the user
    /// selected together, without the ones that another of them holds, or the one at the cursor.
    pub fn selection(&self) -> Vec<&TreeNode> {
        if self.marks.is_empty() {
            return self.cursor().into_iter().collect();
        }
        self.marks.outermost(&self.nodes)
    }

    /// Whether the user is selecting nodes together.
    pub fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Selects no more than the node at the cursor.
    pub fn clear_marks(&mut self, cx: &mut Context<Self>) {
        self.marks.clear();
        cx.notify();
    }

    /// Shows these nodes as about to go elsewhere, and no others.
    pub fn dim(&mut self, ids: impl IntoIterator<Item = SharedString>, cx: &mut Context<Self>) {
        self.dimmed = ids.into_iter().collect();
        cx.notify();
    }

    /// Shows `view` instead of the label of a row and gives it the focus, such as a
    /// [`TextField`](crate::TextField) for a new name. It keeps the focus and what the user typed
    /// while its row is scrolled out of sight. It goes away with its row, or with
    /// [`finish_edit`](Self::finish_edit).
    pub fn edit<V: Render + Focusable>(
        &mut self,
        id: &SharedString,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        self.motion = None;
        self.edit = Some(Edit {
            id: id.clone(),
            view: view.into(),
            focus,
        });
        self.move_cursor(index, cx);
    }

    /// Shows the label again. The tree gets the focus if the view still has it.
    pub fn finish_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.edit.take() {
            if edit.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    fn columns(&self, cx: &App) -> Columns {
        let themed = |icon: TreeIcon, is_expanded| icon.icon(is_expanded, cx).is_some();
        Columns {
            first: self.has_arrows || self.has_icons || themed(TreeIcon::Note, false),
            icons: self.has_arrows
                && (themed(TreeIcon::Folder, false) || themed(TreeIcon::Folder, true)),
        }
    }

    fn index_of(&self, id: &SharedString) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == *id)
    }

    fn parent_of(&self, index: usize) -> Option<usize> {
        let depth = self.nodes.get(index)?.depth;
        self.nodes
            .iter()
            .take(index)
            .rposition(|node| node.depth < depth)
    }

    /// The row at `position` in the window.
    fn row_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let list = self.scroll.0.borrow().base_handle.clone();
        let top = list.bounds().top() + list.offset().y;
        let height = cx.theme().sidebar_row.height;
        let row = (position.y - top) / height;
        let mut row = (row >= 0.0).then_some(row as usize)?;
        if let Some((motion, _)) = &self.motion
            && row > motion.index
        {
            let distance = position.y - top - height * (motion.index + 1);
            match motion.below(distance, self.rows_in_sight(cx), height) {
                Below::Row(below) => row = below,
                Below::Gone => return None,
            }
        }
        (row < self.nodes.len()).then_some(row)
    }

    /// The node at `position` in the window, and where its row is.
    pub fn node_at(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<(&TreeNode, Bounds<Pixels>)> {
        let list = self.scroll.0.borrow().base_handle.clone();
        if self.motion.is_some() || !list.bounds().contains(&position) {
            return None;
        }
        let index = self.row_at(position, cx)?;
        let height = cx.theme().sidebar_row.height;
        let top = list.bounds().top() + list.offset().y + height * index;
        let row = Bounds {
            origin: point(list.bounds().left(), top),
            size: size(list.bounds().size.width, height),
        };
        Some((&self.nodes[index], row))
    }

    /// How many rows fit, with the ones cut off at the edges.
    fn rows_in_sight(&self, cx: &App) -> usize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        (height / cx.theme().sidebar_row.height).ceil() as usize + 1
    }

    /// The rows between the edges, by where the list is scrolled.
    fn in_sight(&self, cx: &App) -> Range<usize> {
        let first = self.rows_above(cx) as usize;
        first..first + self.rows_in_sight(cx)
    }

    /// How many rows are scrolled out at the top.
    fn rows_above(&self, cx: &App) -> f32 {
        let offset = self.scroll.0.borrow().base_handle.offset().y;
        (-offset / cx.theme().sidebar_row.height).max(0.)
    }

    fn corner_of(&self, index: usize, cx: &App) -> Point<Pixels> {
        let list = self.scroll.0.borrow().base_handle.clone();
        let top = cx.theme().sidebar_row.height * index + list.offset().y;
        list.bounds().origin + point(px(0.), top)
    }

    fn moves_together(&self, dragged: &DraggedNode) -> Vec<&TreeNode> {
        if self.marks.has(&dragged.id) {
            return self.marks.outermost(&self.nodes);
        }
        let node = self.nodes.iter().find(|node| node.id == dragged.id);
        node.into_iter().collect()
    }

    fn dragged_rows(&self, dragged: &DraggedNode) -> Vec<usize> {
        let nodes = self.moves_together(dragged).into_iter();
        nodes.filter_map(|node| self.index_of(&node.id)).collect()
    }

    /// Selects only the dragged node when it is none of those selected together, and piles up what
    /// the user drags.
    fn start_drag(
        &mut self,
        dragged: &DraggedNode,
        grip: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Entity<Pile> {
        if !self.marks.has(&dragged.id) {
            self.marks.clear();
            cx.notify();
        }
        let mut rows = self.dragged_rows(dragged);
        let count = rows.len();
        rows.sort_by_key(|row| self.nodes[*row].id != dragged.id);
        rows.truncate(MOST_CARDS);
        let size = icon_size(cx.theme());
        let rows = rows.into_iter().map(|row| {
            let node = &self.nodes[row];
            let icon = node_icon(node, cx).map(|icon| icon.size(size));
            (node.label.clone(), icon, self.corner_of(row, cx))
        });
        let pile = Pile::new(rows, count, grip);
        let pile = cx.new(|_| pile);
        self.drag = Some(Drag {
            node: dragged.clone(),
            pile: pile.clone(),
            grip,
            position: Point::default(),
            drift: px(0.),
            _drifting: None,
        });
        pile
    }

    /// Lets the dragged rows go from the pile to their places, which change when the owner moves
    /// them.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.hover = None;
        let Some(drag) = self.drag.take() else {
            return;
        };
        let list = self.scroll.0.borrow().base_handle.bounds();
        let top = drag.position.y - drag.grip.y - list.top();
        let top = top / cx.theme().sidebar_row.height + self.rows_above(cx);
        for row in self.dragged_rows(&drag.node) {
            let id = self.nodes[row].id.clone();
            self.slides.bring(id, top - row as f32);
        }
        cx.notify();
    }

    fn hint(&self) -> Option<SharedString> {
        Some(match self.hover.as_ref()?.target.as_ref()? {
            DropTarget::Root => tr!("Move to top level").into(),
            DropTarget::Node(id) => {
                let name = &self.nodes.get(self.index_of(id)?)?.label;
                tr!("Move to {name}").into()
            }
        })
    }

    /// Where `dragged` goes when it is dropped on the row `over`, or below the rows for `None`.
    /// There is no such place in the node itself, in what it holds, or where it is already.
    fn drop_target(&self, dragged: &DraggedNode, over: Option<usize>) -> Option<DropTarget> {
        let dragged = self.dragged_rows(dragged);
        let holder = over.and_then(|over| {
            if self.nodes[over].holds_others() {
                Some(over)
            } else {
                self.parent_of(over)
            }
        });
        let is_dragged = |row: &usize| dragged.contains(row);
        let stays = dragged.iter().all(|row| self.parent_of(*row) == holder);
        if stays || over.as_ref().is_some_and(is_dragged) {
            return None;
        }
        let mut holders = std::iter::successors(holder, |index| self.parent_of(*index));
        if holders.any(|holder| is_dragged(&holder)) {
            return None;
        }
        Some(holder.map_or(DropTarget::Root, |holder| {
            DropTarget::Node(self.nodes[holder].id.clone())
        }))
    }

    fn drag_over(
        &mut self,
        event: &DragMoveEvent<DraggedNode>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dragged = event.drag(cx).clone();
        let position = event.event.position;
        if dragged.tree != cx.entity_id() {
            return;
        }
        if let Some(drag) = &mut self.drag {
            drag.position = position;
        }
        if event.bounds.contains(&position) {
            self.aim(&dragged, position, cx);
        } else {
            self.hover = None;
        }
        self.show_hint(cx);
        self.start_drift(position, event.bounds, cx);
        cx.notify();
    }

    fn show_hint(&self, cx: &mut Context<Self>) {
        if let Some(drag) = &self.drag {
            let hint = self.hint();
            drag.pile.update(cx, |pile, cx| pile.set_hint(hint, cx));
        }
    }

    /// Scrolls while the pointer stays near an edge, faster the nearer it is.
    fn start_drift(
        &mut self,
        position: Point<Pixels>,
        area: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let edge = px(EDGE);
        let before = (area.top() + edge - position.y).clamp(px(0.), edge);
        let after = (position.y - area.bottom() + edge).clamp(px(0.), edge);
        let is_beside = position.x < area.left() || position.x > area.right();
        drag.drift = match is_beside {
            true => px(0.),
            false => px(MOST_DRIFT) * ((before - after) / edge),
        };
        if drag.drift == px(0.) {
            drag._drifting = None;
        } else if drag._drifting.is_none() {
            drag._drifting = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(DRIFT_PAUSE).await;
                    if this.update(cx, |this, cx| this.drift(cx)).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    fn drift(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_ref().filter(|_| cx.has_active_drag()) else {
            return;
        };
        let list = self.scroll.0.borrow().base_handle.clone();
        let offset = list.offset();
        let top = (offset.y + drag.drift).clamp(-list.max_offset().y, px(0.));
        if top == offset.y {
            return;
        }
        list.set_offset(point(offset.x, top));
        let (node, position) = (drag.node.clone(), drag.position);
        if list.bounds().contains(&position) {
            self.aim(&node, position, cx);
            self.show_hint(cx);
        }
        cx.notify();
    }

    fn aim(&mut self, dragged: &DraggedNode, position: Point<Pixels>, cx: &mut Context<Self>) {
        let over = self.row_at(position, cx);
        let target = self.drop_target(dragged, over);
        let over = over.map(|over| &self.nodes[over]);
        let over_id = over.map(|node| node.id.clone());
        if let Some(hover) = &mut self.hover
            && hover.over == over_id
        {
            hover.target = target;
            return;
        }
        let opens = over
            .filter(|node| node.is_expanded == Some(false) && node.id != dragged.id)
            .map(|node| {
                let id = node.id.clone();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(OPEN_DELAY).await;
                    this.update(cx, |this, cx| this.open_under_drag(id, cx))
                        .ok();
                })
            });
        self.hover = Some(Hover {
            over: over_id,
            target,
            _open: opens,
        });
    }

    fn open_under_drag(&mut self, id: SharedString, cx: &mut Context<Self>) {
        let is_closed = self
            .index_of(&id)
            .is_some_and(|index| self.nodes[index].is_expanded == Some(false));
        if is_closed && cx.has_active_drag() {
            self.toggle(id, true, cx);
        }
    }

    fn drop_node(&mut self, dragged: &DraggedNode, window: &mut Window, cx: &mut Context<Self>) {
        if dragged.tree != cx.entity_id() {
            self.hover = None;
            return;
        }
        let over = self.row_at(window.mouse_position(), cx);
        if let Some(target) = self.drop_target(dragged, over) {
            let moved = self.moves_together(dragged).into_iter();
            cx.emit(TreeEvent::Move {
                ids: moved.map(|node| node.id.clone()).collect(),
                to: match target {
                    DropTarget::Root => None,
                    DropTarget::Node(id) => Some(id),
                },
            });
        }
        self.let_go(cx);
    }

    fn move_cursor(&mut self, index: usize, cx: &mut Context<Self>) {
        self.typed = TypedName::default();
        if index < self.nodes.len() {
            self.cursor = Some(index);
            self.gap = None;
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Moves the cursor and selects only its node.
    fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.marks.clear();
        self.move_cursor(index, cx);
    }

    /// Moves the cursor and selects everything on the way from where the selection started.
    fn extend_to(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.nodes.len() {
            self.marks.extend(&self.nodes, self.cursor, index);
            self.move_cursor(index, cx);
        }
    }

    fn next_row(&self) -> usize {
        match (self.cursor, &self.gap) {
            (Some(cursor), _) => cursor + 1,
            (None, Some(gap)) => gap.index.min(self.nodes.len().saturating_sub(1)),
            (None, None) => 0,
        }
    }

    fn previous_row(&self) -> usize {
        let gap = self.gap.as_ref();
        let from = self
            .cursor
            .or_else(|| gap.map(|gap| gap.index.min(self.nodes.len())));
        from.map_or(0, |from| from.saturating_sub(1))
    }

    fn last_row(&self) -> usize {
        self.nodes.len().saturating_sub(1)
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.go_to(self.next_row().min(self.last_row()), cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.go_to(self.previous_row(), cx);
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.go_to(0, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.go_to(self.last_row(), cx);
    }

    fn extend_to_next(&mut self, _: &ExtendToNext, _: &mut Window, cx: &mut Context<Self>) {
        self.extend_to(self.next_row().min(self.last_row()), cx);
    }

    fn extend_to_previous(&mut self, _: &ExtendToPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.extend_to(self.previous_row(), cx);
    }

    fn extend_to_first(&mut self, _: &ExtendToFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.extend_to(0, cx);
    }

    fn extend_to_last(&mut self, _: &ExtendToLast, _: &mut Window, cx: &mut Context<Self>) {
        self.extend_to(self.last_row(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.marks.mark_all(&self.nodes);
        cx.notify();
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() && cx.has_active_drag() {
            cx.stop_active_drag(window);
            self.let_go(cx);
        } else if self.marks.is_empty() {
            cx.propagate();
        } else {
            self.clear_marks(cx);
        }
    }

    /// Goes to the next row whose name starts with what the user types.
    fn type_name(&mut self, typed: &str, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let mut name = std::mem::take(&mut self.typed);
        if let Some(index) = name.find(typed, &self.nodes, self.cursor, now) {
            self.go_to(index, cx);
        }
        self.typed = name;
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let held = keystroke.modifiers;
        let is_command = held.control || held.platform || held.function;
        let typed = keystroke.key_char.as_deref().filter(|typed| {
            !is_command && !typed.is_empty() && !typed.chars().any(char::is_control)
        });
        if let Some(typed) = typed.filter(|_| self.focus.is_focused(window)) {
            self.type_name(typed, cx);
            cx.stop_propagation();
        }
    }

    fn type_or_confirm(&mut self, _: &TypeOrConfirm, _: &mut Window, cx: &mut Context<Self>) {
        if self.typed.is_under_way(cx.background_executor().now()) {
            self.type_name(" ", cx);
        } else {
            self.open_cursor(false, cx);
        }
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(cursor), Some(node)) = (self.cursor, self.cursor()) else {
            return;
        };
        match node.is_expanded {
            Some(false) => self.toggle(node.id.clone(), true, cx),
            Some(true) => {
                let child = self.nodes.get(cursor + 1);
                if child.is_some_and(|child| child.depth > node.depth) {
                    self.go_to(cursor + 1, cx);
                }
            }
            None => {}
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(cursor), Some(node)) = (self.cursor, self.cursor()) else {
            return;
        };
        if node.is_expanded == Some(true) {
            self.toggle(node.id.clone(), false, cx);
            return;
        }
        if let Some(parent) = self.parent_of(cursor) {
            self.go_to(parent, cx);
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.open_cursor(false, cx);
    }

    /// Opens the node at the cursor, or shows or hides what it holds.
    fn open_cursor(&mut self, in_new_tab: bool, cx: &mut Context<Self>) {
        let Some(node) = self.cursor() else {
            return;
        };
        let id = node.id.clone();
        match node.is_expanded {
            Some(is_expanded) => self.toggle(id, !is_expanded, cx),
            None => cx.emit(TreeEvent::Open { id, in_new_tab }),
        }
    }

    fn click(&mut self, index: usize, event: &ClickEvent, cx: &mut Context<Self>) {
        let held = event.modifiers();
        if held.shift {
            self.extend_to(index, cx);
        } else if held.secondary(cx) {
            if let Some(node) = self.nodes.get(index) {
                let cursor = self.cursor.and_then(|cursor| self.nodes.get(cursor));
                self.marks.toggle(node, cursor);
            }
            self.move_cursor(index, cx);
        } else {
            self.go_to(index, cx);
            self.open_cursor(false, cx);
        }
    }

    fn rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let motion = self.motion.as_ref().map(|(motion, _)| motion);
        let motion = motion.filter(|motion| range.contains(&motion.index));
        range
            .map(|index| match motion {
                Some(motion) if index == motion.index => self.moving_rows(motion, window, cx),
                Some(motion) if index > motion.index => div().into_any_element(),
                _ => self.row_of(index, window, cx),
            })
            .collect()
    }

    /// The row of the node that opens or closes, with all below it, which is on the way.
    fn moving_rows(&self, motion: &Motion, window: &Window, cx: &Context<Self>) -> AnyElement {
        let row_height = cx.theme().sidebar_row.height;
        let visible = self.rows_in_sight(cx);
        let drawn = motion.drawn(visible);
        let height = motion.height(visible, row_height);
        let row = |row| div().h(row_height).child(row);
        let gone = motion.gone().iter().take(drawn);
        let gone = gone.map(|node| row(self.row(None, node, Place::default(), window, cx)));
        let held = motion.index + 1..motion.next().min(motion.index + 1 + drawn);
        let held = held.map(|index| row(self.row_of(index, window, cx)));
        let after = motion.next()..self.nodes.len().min(motion.next() + visible);
        let after = after.map(|index| row(self.row_of(index, window, cx)));
        div()
            .relative()
            .h(row_height)
            .child(self.row_of(motion.index, window, cx))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(row_height)
                    .h(height)
                    .overflow_hidden()
                    .opacity(motion.shown())
                    .children(gone)
                    .children(held),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(row_height + height)
                    .children(after),
            )
            .into_any_element()
    }

    fn row_of(&self, index: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
        let Some(node) = self.nodes.get(index) else {
            return div().into_any_element();
        };
        let place = self.places.get(index).copied().unwrap_or_default();
        self.row(Some(index), node, place, window, cx)
    }

    /// `index` is `None` for a row that the tree no longer has, which takes no clicks.
    fn row(
        &self,
        index: Option<usize>,
        node: &TreeNode,
        place: Place,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let is_cursor = index.is_some() && self.cursor == index;
        let styles = cx.styles();
        let theme = cx.theme();
        let is_active = self.active.as_ref() == Some(&node.id);
        let is_marked = index.is_some() && self.marks.has(&node.id);
        let touches_marked = |neighbor: Option<usize>| {
            let node = neighbor.and_then(|neighbor| self.nodes.get(neighbor));
            is_marked && node.is_some_and(|node| self.marks.has(&node.id))
        };
        let joins_above = touches_marked(index.and_then(|index| index.checked_sub(1)));
        let joins_below = touches_marked(index.map(|index| index + 1));
        let style = match is_marked {
            true => &styles.tree.marked,
            false => self.style_of(node, &styles.tree),
        };
        let (mut share, distance) = match index {
            Some(_) => (self.slides.share(&node.id), self.slides.distance(&node.id)),
            None => (1., 0.),
        };
        if self.dimmed.contains(&node.id) || index.is_some_and(|index| self.is_dragged(index)) {
            share *= 0.5;
        }
        let guides = (0..node.depth).map(|_| {
            div()
                .flex_none()
                .h_full()
                .w(theme.metrics.scaled(INDENT))
                .pl(rems_from_px(7.0))
                .child(div().h_full().w(px(1.0)).bg(theme.colors.sidebar_guide))
        });
        let chevron = node.is_expanded.map(|is_expanded| {
            let motion = self.motion.as_ref().map(|(motion, _)| motion);
            let motion = motion.filter(|motion| index == Some(motion.index));
            TreeArrow::new(is_expanded, IconSize::Disclosure, theme.colors.text_muted)
                .turned(motion.map(Motion::shown))
        });
        let dragged = DraggedNode {
            tree: cx.entity_id(),
            id: node.id.clone(),
            label: node.label.clone(),
        };
        let icon = node_icon(node, cx).map(|icon| icon.size(icon_size(theme)));
        let columns = self.columns(cx);
        let (first, second) = match columns.icons {
            true => (None, icon),
            false => (icon, None),
        };
        let column = || div().flex_none().w(column_width(theme));
        let first = columns
            .first
            .then(|| column().children(chevron).children(first));
        let second = columns.icons.then(|| column().children(second));
        let is_edited = self.edit.as_ref().is_some_and(|edit| edit.id == node.id);
        let row = style
            .apply(div().id(node.id.clone()), window)
            .when(index.is_some(), |row| {
                row.role(Role::TreeItem)
                    .aria_label(node.label.clone())
                    .aria_level(node.depth + 1)
                    .aria_position_in_set(place.position)
                    .aria_size_of_set(place.count)
                    .aria_selected(is_active || is_marked)
                    .when_some(node.is_expanded, |row, is_expanded| {
                        row.aria_expanded(is_expanded)
                    })
            })
            .when(is_cursor, |row| row.aria_active_descendant())
            .when(joins_above, |row| row.rounded_t(px(0.0)))
            .when(joins_below, |row| row.rounded_b(px(0.0)))
            .when(is_marked && is_active, |row| {
                row.font_weight(FontWeight::SEMIBOLD)
            })
            .when(share < 1., |row| row.opacity(share))
            .relative()
            .top(theme.sidebar_row.height * distance)
            .flex()
            .items_center()
            .w_full()
            .h(theme.sidebar_row.height)
            .px(theme.metrics.scaled(ROW_PADDING))
            .when_some(index, |row, index| {
                row.on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.click(index, event, cx);
                }))
                .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.is_middle_click() {
                        this.go_to(index, cx);
                        this.open_cursor(true, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        if this
                            .nodes
                            .get(index)
                            .is_some_and(|node| this.marks.has(&node.id))
                        {
                            this.move_cursor(index, cx);
                        } else {
                            this.go_to(index, cx);
                        }
                    }),
                )
            })
            .when(index.is_some() && self.is_movable && !is_edited, |row| {
                let tree = cx.entity();
                row.on_drag(dragged, move |dragged, grip, _, cx| {
                    tree.update(cx, |tree, cx| tree.start_drag(dragged, grip, cx))
                })
            })
            .children(guides)
            .children(first)
            .children(second)
            .when(!is_edited, |row| {
                let label = Label::new(node.label.clone()).font_size(theme.sidebar_row.text_size);
                row.child(div().flex_1().min_w_0().child(label))
            });
        row.into_any_element()
    }

    fn style_of<'a>(&self, node: &TreeNode, styles: &'a Styles) -> &'a ControlStyle {
        if self.active.as_ref() == Some(&node.id) {
            &styles.active
        } else if node.is_expanded.is_some() {
            &styles.folder
        } else {
            &styles.rest
        }
    }

    /// Whether the row goes along with what the user drags.
    fn is_dragged(&self, index: usize) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        let mut row = Some(index);
        while let Some(index) = row {
            let id = &self.nodes[index].id;
            if *id == drag.node.id || self.marks.has(&drag.node.id) && self.marks.has(id) {
                return true;
            }
            row = self.parent_of(index);
        }
        false
    }

    /// Goes one frame on, and asks for the next one while something moves.
    fn move_rows(&mut self, window: &Window, cx: &App) {
        let now = cx.background_executor().now();
        let last = self.last_frame.replace(now).unwrap_or(now);
        let elapsed = now.duration_since(last);
        let mut is_moving = self.slides.advance(elapsed, cx);

        let has_ring = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let place = self.cursor.filter(|_| has_ring).map(|cursor| cursor as f32);
        self.ring = place.map(|place| {
            let mut ring = self.ring.unwrap_or_else(|| Spring::at(place, RING));
            ring.go_to(place);
            ring.advance(elapsed, cx);
            is_moving |= !ring.is_still();
            ring
        });

        let target = self.hover.as_ref().and_then(|hover| hover.target.as_ref());
        let rows = match target {
            Some(DropTarget::Node(id)) => self.index_of(id),
            _ => None,
        };
        let rows = rows.map(|row| (row as f32, 1. + held_by(&self.nodes, row).len() as f32));
        if let Some((top, height)) = rows {
            let glow = self.glow.get_or_insert_with(|| Glow {
                top: Spring::at(top, MOVE),
                height: Spring::at(height, MOVE),
                share: Spring::at(0., GLOW),
            });
            glow.top.go_to(top);
            glow.height.go_to(height);
        }
        if let Some(glow) = &mut self.glow {
            glow.share.go_to(if rows.is_some() { 1. } else { 0. });
            for spring in [&mut glow.top, &mut glow.height, &mut glow.share] {
                spring.advance(elapsed, cx);
                is_moving |= !spring.is_still();
            }
        }
        self.glow
            .take_if(|glow| rows.is_none() && glow.share.is_still());

        match is_moving {
            true => window.request_animation_frame(),
            false => self.last_frame = None,
        }
    }

    /// A place of this many rows below the first, which does not depend on a row that is there.
    fn place(&self, top: f32, cx: &App) -> Div {
        let height = cx.theme().sidebar_row.height;
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(height * (top - self.rows_above(cx)))
            .h(height)
    }

    /// What is under the rows while they move.
    fn backdrop(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let glow = self.glow.as_ref().map(|glow| {
            let light = self
                .place(glow.top.value(), cx)
                .h(cx.theme().sidebar_row.height * glow.height.value())
                .opacity(glow.share.value().clamp(0., 1.));
            cx.styles().tree.drop_target.apply_rest(light)
        });
        let leaving = self.slides.leaving().iter().map(|row| {
            let place = self.place(row.top, cx).opacity(row.share());
            place.child(self.row(None, &row.node, Place::default(), window, cx))
        });
        div()
            .id("backdrop")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(glow)
            .children(leaving)
    }
}

fn places(nodes: &[TreeNode]) -> Vec<Place> {
    let mut places = vec![Place::default(); nodes.len()];
    let mut open_groups: Vec<Vec<usize>> = Vec::new();
    let mut close = |group: Vec<usize>| {
        let count = group.len();
        for (position, index) in group.into_iter().enumerate() {
            places[index] = Place {
                position: position + 1,
                count,
            };
        }
    };
    for (index, node) in nodes.iter().enumerate() {
        while open_groups.len() > node.depth + 1 {
            if let Some(group) = open_groups.pop() {
                close(group);
            }
        }
        open_groups.resize_with(node.depth + 1, Vec::new);
        if let Some(group) = open_groups.last_mut() {
            group.push(index);
        }
    }
    open_groups.into_iter().for_each(close);
    places
}

/// The ring of the keyboard, which goes from row to row.
struct Ring {
    /// In rows.
    top: f32,
    style: ControlStyle,
}

impl UniformListDecoration for Ring {
    fn compute(
        &self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: Point<Pixels>,
        row_height: Pixels,
        _: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let ring = div()
            .absolute()
            .top(row_height * self.top)
            .left_0()
            .right_0()
            .h(row_height)
            .rounded(cx.theme().metrics.row_radius);
        div()
            .relative()
            .size_full()
            .child(self.style.apply_focus_ring(ring))
            .into_any_element()
    }
}

/// Draws the view of an [`Edit`] over its row. Rows out of sight are not laid out, but this is, so
/// the view keeps the focus there.
struct EditOverRow {
    index: usize,
    left: Pixels,
    view: AnyView,
}

impl UniformListDecoration for EditOverRow {
    fn compute(
        &self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: Point<Pixels>,
        row_height: Pixels,
        _: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top(row_height * self.index)
                    .left(self.left)
                    .right(cx.theme().metrics.scaled(ROW_PADDING))
                    .h(row_height)
                    .flex()
                    .items_center()
                    .occlude()
                    .child(self.view.clone()),
            )
            .into_any_element()
    }
}

impl EventEmitter<TreeEvent> for Tree {}

impl Focusable for Tree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Tree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.hover = None;
            self.drag = None;
        }
        self.move_rows(window, cx);
        let now = cx.background_executor().now();
        if let Some((motion, started)) = &mut self.motion {
            if motion.advance(now.duration_since(*started)) {
                window.request_animation_frame();
            } else {
                self.motion = None;
            }
        }
        // The list gets shorter with its rows, so that the end of it does not jump.
        let row_height = cx.theme().sidebar_row.height;
        let leaving = self.motion.as_ref().map_or(0, |(motion, _)| {
            if motion.gone().is_empty() {
                return 0;
            }
            (motion.height(self.rows_in_sight(cx), row_height) / row_height).ceil() as usize
        });
        // An empty row at the end keeps a place for the top level when the rows fill the tree.
        let rows = self.nodes.len() + leaving + usize::from(self.is_movable);
        let target = self.hover.as_ref().and_then(|hover| hover.target.as_ref());
        let is_drop_target = target == Some(&DropTarget::Root);
        let edit = self.edit.as_ref().and_then(|edit| {
            let index = self.index_of(&edit.id)?;
            Some(EditOverRow {
                index,
                left: label_left(&self.nodes[index], self.columns(cx), cx),
                view: edit.view.clone(),
            })
        });
        let ring = self.ring.zip(self.cursor()).map(|(ring, node)| Ring {
            top: ring.value() + self.slides.distance(&node.id),
            style: self.style_of(node, &cx.styles().tree).clone(),
        });
        let scroll = self.scroll.0.borrow().base_handle.clone();
        div()
            .id("tree")
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if this.edit.is_some() || this.row_at(event.position, cx).is_some() {
                    return;
                }
                this.clear_marks(cx);
                if event.button == MouseButton::Right {
                    this.cursor = None;
                    this.gap = None;
                }
            }))
            .on_key_down(cx.listener(Self::key_down))
            .when(self.focus.is_focused(window), |tree| {
                tree.key_context(actions::TREE)
            })
            .track_focus(&self.focus)
            .role(Role::Tree)
            .aria_label(self.label.clone())
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::type_or_confirm))
            .on_action(cx.listener(Self::extend_to_next))
            .on_action(cx.listener(Self::extend_to_previous))
            .on_action(cx.listener(Self::extend_to_first))
            .on_action(cx.listener(Self::extend_to_last))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::cancel))
            .when(self.is_movable, |tree| {
                tree.on_drag_move(cx.listener(Self::drag_over))
                    .on_drop(cx.listener(Self::drop_node))
            })
            .relative()
            .size_full()
            .when(is_drop_target, |tree| {
                cx.styles().tree.drop_target.apply_rest(tree)
            })
            .child(self.backdrop(window, cx))
            .child(
                uniform_list("rows", rows, cx.processor(Self::rows))
                    .track_scroll(&self.scroll)
                    .when_some(ring, UniformList::with_decoration)
                    .when_some(edit, UniformList::with_decoration)
                    .size_full(),
            )
            .child(Scrollbar::new("scrollbar", scroll))
    }
}
