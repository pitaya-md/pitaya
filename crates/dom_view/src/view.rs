use std::{ops::Range, rc::Rc, sync::Arc};

use gpui::{
    A11ySubtreeBuilder, AnyElement, AnyTooltip, App, Bounds, Context, Corners, Element, ElementId,
    Entity, EntityId, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, Radians, Render,
    RenderImage, SharedString, Style, Subscription, Task, TransformationMatrix, Window, WindowId,
    accesskit::Role, canvas, point, px, relative, size,
};
use picture_limits::{SvgLoader, drawing_scale};
use plugin_host::dom::{self, NodeId};
use rustc_hash::{FxHashMap, FxHashSet};
use taffy::{AvailableSpace, Point, Size};
use ui::{ThemeContext, Tooltip};

use crate::{
    Unsupported,
    area::Area,
    boxes::{BoxId, BoxTree, Content, Page, Source},
    control::{self, ControlKind, Fields},
    document::{Changes, PluginDocument, ScrollRequest},
    events::Pointer,
    extent, layout,
    paint::{ControlPlace, DisplayList, Item, ItemKind, Painter},
    selection::{SelectedRanges, Selection},
    style::{Display, NodeStyles, ObjectFit},
    svg::{self, SvgPaint, SvgSource},
    text::{TextCache, TextMeasurer},
};

/// What a view needs from outside of the document.
pub trait Resources {
    /// The picture at the address that an `<img>` has. The view asks again when the picture is
    /// there, if [`Window::use_asset`] or a notification of the view follows.
    fn image(&self, source: &str, window: &mut Window, cx: &mut App) -> ImageState;

    /// The SVG file of an icon that a plugin names, such as `lucide-star`.
    fn icon(&self, name: &str) -> Option<Arc<[u8]>>;
}

#[derive(Clone)]
pub enum ImageState {
    Loading,
    /// There is no picture that may be shown.
    Missing,
    Loaded(Arc<RenderImage>),
}

/// How a view takes its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizing {
    /// It fills the space that it gets, and its content scrolls.
    Fill,
    /// It is as high as its content.
    Fit,
    /// It is as wide and as high as its content, for a row of small things.
    Hug,
}

/// How large the parts of an element are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// Inside the border.
    pub client: gpui::Size<Pixels>,
    /// Inside the padding.
    pub content: gpui::Size<Pixels>,
    /// With what is scrolled out of view.
    pub scroll: gpui::Size<Pixels>,
}

/// Something in the view moved or has another size. It comes after the frame that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutChanged;

impl EventEmitter<LayoutChanged> for DomView {}

/// Draws one node of a plugin's document and tells the plugin what the user does there.
pub struct DomView {
    pub(crate) document: Entity<PluginDocument>,
    pub(crate) root: NodeId,
    page: Option<Page>,
    sizing: Sizing,
    resources: Rc<dyn Resources>,
    pub(crate) tree: BoxTree,
    text: TextCache,
    available: Option<Size<AvailableSpace>>,
    needs_layout: bool,
    /// Whether something is elsewhere, or has another size, than in the last frame.
    has_moved: bool,
    /// Where the view was in the last frame.
    pub(crate) area: Area,
    pub(crate) list: Rc<DisplayList>,
    /// What the view covers in its window, as of the last frame.
    hitbox: Option<(WindowId, Hitbox)>,
    pub(crate) scrolls: FxHashMap<NodeId, Point<f32>>,
    pub(crate) pending_scrolls: Vec<(NodeId, ScrollRequest)>,
    pub(crate) fields: Fields,
    svgs: FxHashMap<NodeId, Rc<DrawnSvg>>,
    images: FxHashMap<NodeId, Arc<RenderImage>>,
    loading: FxHashSet<BoxId>,
    pub(crate) selection: Selection,
    pub(crate) pointer: Pointer,
    pub(crate) focus: FocusHandle,
    follows_focus: bool,
    pub(crate) tooltip: Option<ShownTooltip>,
    pub(crate) tooltip_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

struct DrawnSvg {
    name: SharedString,
    source: SvgSource,
}

pub(crate) struct ShownTooltip {
    pub(crate) node: NodeId,
    pub(crate) text: SharedString,
}

impl DomView {
    pub fn new(
        document: Entity<PluginDocument>,
        root: NodeId,
        sizing: Sizing,
        resources: Rc<dyn Resources>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_page(document, root, None, sizing, resources, window, cx)
    }

    /// Draws what a document has on its page besides the parts that are drawn elsewhere, such as
    /// a list that a plugin puts under a field. The view has to cover the window. It takes the
    /// pointer only where it draws something.
    pub fn page(
        document: Entity<PluginDocument>,
        body: NodeId,
        is_drawn_elsewhere: fn(&dom::Element) -> bool,
        resources: Rc<dyn Resources>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page {
            body,
            is_drawn_elsewhere,
        };
        Self::with_page(
            document,
            body,
            Some(page),
            Sizing::Fill,
            resources,
            window,
            cx,
        )
    }

    fn with_page(
        document: Entity<PluginDocument>,
        root: NodeId,
        page: Option<Page>,
        sizing: Sizing,
        resources: Rc<dyn Resources>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        document.update(cx, |document, _| document.add_view(this));
        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.subscribe(&document, |view, _, changes: &Rc<Changes>, cx| {
                view.follow(changes, cx);
            }),
            cx.on_focus(&focus, window, |view, _, cx| view.focus_changed(cx)),
            cx.on_blur(&focus, window, |view, _, cx| view.focus_changed(cx)),
            Self::follow_keys(window, cx),
        ];
        let mut view = Self {
            document,
            root,
            page,
            sizing,
            resources,
            tree: BoxTree::default(),
            text: TextCache::default(),
            available: None,
            needs_layout: true,
            has_moved: true,
            area: Area::default(),
            list: Rc::default(),
            hitbox: None,
            scrolls: FxHashMap::default(),
            pending_scrolls: Vec::new(),
            fields: Fields::default(),
            svgs: FxHashMap::default(),
            images: FxHashMap::default(),
            loading: FxHashSet::default(),
            selection: Selection::default(),
            pointer: Pointer::default(),
            focus,
            follows_focus: true,
            tooltip: None,
            tooltip_task: None,
            _subscriptions: subscriptions,
        };
        view.rebuild(cx);
        view
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn document(&self) -> &Entity<PluginDocument> {
        &self.document
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let (tree, root, page) = (&mut self.tree, self.root, self.page);
        self.document.update(cx, |document, _| match page {
            Some(page) => tree.build_page(document, page),
            None => tree.build(document, root),
        });
        self.svgs.clear();
        self.selection.clear();
        self.needs_layout = true;
        self.forget_removed();
        cx.notify();
    }

    fn forget_removed(&mut self) {
        let tree = &self.tree;
        let is_there = |node: &NodeId| tree.of_node(*node).is_some();
        self.fields.retain(|node| is_there(&node));
        self.svgs.retain(|node, _| is_there(node));
        self.images.retain(|node, _| is_there(node));
        self.scrolls.retain(|node, _| is_there(node));
        let is_live = |id: &BoxId| tree.get(*id).is_some();
        self.loading.retain(is_live);
    }

    /// Brings the boxes up to date with the document, no further than something changed.
    fn follow(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        self.follows_focus |= changes.is_focus_moved;
        self.pending_scrolls.extend(changes.scrolls.iter().cloned());
        let has_root = self.tree.of_node(self.root).is_some();
        if changes.is_everything || (!has_root && !changes.styles.is_empty()) {
            self.rebuild(cx);
            return;
        }
        let mut stale: FxHashSet<BoxId> = FxHashSet::default();
        let tree = &mut self.tree;
        let is_root_changed = self.document.update(cx, |document, _| {
            for node in &changes.children {
                stale.extend(tree.around(document, *node));
            }
            for node in &changes.contents {
                let own = tree.of_node(*node);
                let is_replaced = |id: &BoxId| tree[*id].is_replaced();
                let around = own.or_else(|| tree.around(document, *node));
                stale.extend(around.filter(is_replaced));
                stale.extend(
                    own.filter(|id| matches!(tree[*id].display, Display::Cell | Display::Column)),
                );
            }
            for (node, moves) in &changes.styles {
                if tree.is_page(*node) {
                    continue;
                }
                let Some(styles) = document.style(*node) else {
                    continue;
                };
                let parent = document.document().get(*node).map(|node| node.parent);
                let around = |tree: &BoxTree| parent.and_then(|node| tree.around(document, node));
                let Some(id) = tree.of_node(*node) else {
                    stale.extend(around(tree));
                    continue;
                };
                if !is_same_kind(tree, id, &styles) {
                    if *node == self.root {
                        return true;
                    }
                    stale.extend(around(tree));
                    continue;
                }
                tree.set_style(id, styles.own.clone());
                let holds_style = tree[id].inline().is_some()
                    || tree[id]
                        .children
                        .iter()
                        .any(|child| !matches!(tree[*child].source, Source::Element(_)));
                if holds_style || *moves || matches!(tree[id].content, Content::Svg) {
                    stale.insert(id);
                }
                if *moves && let Some(parent) = tree[id].parent {
                    if tree[parent].inline().is_some() || tree[id].style.order != 0 {
                        stale.insert(parent);
                    }
                    tree.invalidate(parent);
                }
            }
            false
        });
        if is_root_changed {
            self.rebuild(cx);
            return;
        }
        for id in &stale {
            if self.tree.get(*id).is_none() {
                continue;
            }
            self.svgs.remove(&self.tree[*id].node());
            if self.selection.ranges.contains_key(id) {
                self.selection.clear();
            }
            let tree = &mut self.tree;
            self.document
                .update(cx, |document, _| tree.rebuild_children(document, *id));
        }
        if !stale.is_empty() {
            self.forget_removed();
        }
        self.needs_layout |= !stale.is_empty() || changes.styles.iter().any(|(_, moves)| *moves);
        cx.notify();
    }

    /// Finds out how large images and controls are by themselves.
    fn measure_replaced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut pending: Vec<BoxId> = std::mem::take(&mut self.tree.unsized_boxes);
        pending.extend(self.loading.drain());
        for id in pending {
            let Some(layout_box) = self.tree.get(id) else {
                continue;
            };
            let node = layout_box.node();
            let style = layout_box.style.clone();
            let natural = match &layout_box.content {
                Content::Boxes | Content::Inline(_) | Content::Table => continue,
                Content::Svg => {
                    let (width, height) = svg::natural_size(self.document.read(cx), node);
                    Size { width, height }
                }
                Content::Image => match self.load_image(node, window, cx) {
                    ImageState::Loaded(image) => {
                        let size = image.size(0);
                        self.images.insert(node, image);
                        Size {
                            width: i32::from(size.width) as f32,
                            height: i32::from(size.height) as f32,
                        }
                    }
                    state => {
                        self.images.remove(&node);
                        if matches!(state, ImageState::Loading) {
                            self.loading.insert(id);
                        }
                        Size::ZERO
                    }
                },
                Content::Unsupported(tag) => {
                    let text = format!("<{tag}>");
                    let mut measurer = TextMeasurer::new(&mut self.text, window.text_system());
                    let metrics = measurer.metrics(&style.text);
                    Size {
                        width: measurer.width(&style.text, &text),
                        height: metrics.ascent + metrics.descent,
                    }
                }
                Content::Control(kind) => self.control_size(*kind, node, window, cx),
            };
            let layout_box = self.tree.get_mut(id);
            if layout_box.natural_size != Some(natural) {
                layout_box.natural_size = Some(natural);
                self.tree.invalidate(id);
                self.needs_layout = true;
            }
        }
    }

    fn control_size(
        &mut self,
        kind: ControlKind,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Size<f32> {
        let document = self.document.read(cx);
        let Some(element) = document.document().element(node) else {
            return Size::ZERO;
        };
        match kind {
            ControlKind::Text { has_lines } => {
                let Some(id) = self.tree.of_node(node) else {
                    return Size::ZERO;
                };
                let (width, height) =
                    control::field_size(element, has_lines, &self.tree[id].style.text);
                Size { width, height }
            }
            ControlKind::Color => Size {
                width: 40.0,
                height: 18.0,
            },
            kind => {
                let Some(mut element) = control::element(kind, node, &self.document, None, cx)
                else {
                    return Size::ZERO;
                };
                let size = element.layout_as_root(
                    size(
                        gpui::AvailableSpace::MaxContent,
                        gpui::AvailableSpace::MaxContent,
                    ),
                    window,
                    cx,
                );
                let width = match kind {
                    ControlKind::Slider | ControlKind::Progress => 160.0,
                    _ => size.width.into(),
                };
                Size {
                    width,
                    height: size.height.into(),
                }
            }
        }
    }

    fn load_image(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ImageState {
        let source = self
            .document
            .read(cx)
            .document()
            .element(node)
            .and_then(|element| element.attributes.get("src"))
            .cloned();
        match source {
            Some(source) => self.resources.clone().image(&source, window, cx),
            None => ImageState::Missing,
        }
    }

    /// Lays out what changed, after [`Self::measure_replaced`]. The answer is the size of the
    /// whole.
    fn lay_out(&mut self, available: Size<AvailableSpace>, window: &mut Window) -> Size<f32> {
        if self.needs_layout || self.available != Some(available) {
            if let (AvailableSpace::Definite(width), AvailableSpace::Definite(height)) =
                (available.width, available.height)
            {
                self.tree.fit_page(Size { width, height });
            }
            let text = TextMeasurer::new(&mut self.text, window.text_system());
            layout::lay_out(&mut self.tree, text, available);
            extent::measure(&mut self.tree);
            self.available = Some(available);
            self.needs_layout = false;
            self.has_moved = true;
        }
        self.scroll_as_asked();
        match self.tree.root() {
            Some(root) => self.tree[root].layout.size,
            None => Size::ZERO,
        }
    }

    fn scroll_limit(&self, id: BoxId) -> Point<f32> {
        let layout_box = &self.tree[id];
        let layout = &layout_box.layout;
        let inner = layout.size - layout.border.sum_axes();
        Point {
            x: (layout_box.scroll_size.width - inner.width).max(0.0),
            y: (layout_box.scroll_size.height - inner.height).max(0.0),
        }
    }

    /// Scrolls a box and answers whether it moved.
    pub(crate) fn scroll_to(&mut self, id: BoxId, to: Point<f32>) -> bool {
        let limit = self.scroll_limit(id);
        let to = Point {
            x: to.x.clamp(0.0, limit.x),
            y: to.y.clamp(0.0, limit.y),
        };
        let node = self.tree[id].node();
        let before = self.scrolls.insert(node, to);
        let has_moved = before.unwrap_or(Point::ZERO) != to;
        self.has_moved |= has_moved;
        has_moved
    }

    fn scroll_as_asked(&mut self) {
        for (node, request) in std::mem::take(&mut self.pending_scrolls) {
            match request {
                ScrollRequest::To { left, top } => {
                    if let Some(id) = self.tree.of_node(node) {
                        self.scroll_to(id, Point { x: left, y: top });
                    }
                }
                ScrollRequest::IntoView { block } => self.scroll_into_view(node, &block),
            }
        }
    }

    fn scroll_into_view(&mut self, node: NodeId, block: &str) {
        let Some(mut next) = self.tree.of_node(node) else {
            return;
        };
        while let Some(parent) = self.tree[next].hoisted_in.or(self.tree[next].parent) {
            next = parent;
            let scroll = self.tree[next].style.scroll;
            if !scroll.x.is_container() && !scroll.y.is_container() {
                continue;
            }
            let (Some(target), Some(own)) = (self.area_of(node), self.box_area(next)) else {
                return;
            };
            let view = own.inset(self.tree[next].layout.border);
            let at = self
                .scrolls
                .get(&self.tree[next].node())
                .copied()
                .unwrap_or(Point::ZERO);
            let nearest = |from: f32, to: f32, start: f32, end: f32| {
                if from < start {
                    from - start
                } else if to > end {
                    (to - end).min(from - start)
                } else {
                    0.0
                }
            };
            let down = match block {
                "center" => (target.top + target.bottom) / 2.0 - (view.top + view.bottom) / 2.0,
                "end" => target.bottom - view.bottom,
                "nearest" => nearest(target.top, target.bottom, view.top, view.bottom),
                _ => target.top - view.top,
            };
            let across = nearest(target.left, target.right, view.left, view.right);
            self.scroll_to(
                next,
                Point {
                    x: at.x + across,
                    y: at.y + down,
                },
            );
        }
    }

    /// Where a box is in the window.
    pub(crate) fn box_area(&self, id: BoxId) -> Option<Area> {
        let size = self.tree.get(id)?.layout.size;
        let (mut x, mut y) = (self.area.left, self.area.top);
        let mut next = Some(id);
        while let Some(id) = next {
            let layout_box = &self.tree[id];
            x += layout_box.layout.location.x;
            y += layout_box.layout.location.y;
            let is_hoisted = layout_box.style.is_out_of_flow();
            next = if is_hoisted {
                layout_box.hoisted_in
            } else {
                layout_box.parent
            };
            if let Some(parent) = next {
                let parent = &self.tree[parent];
                if !is_hoisted {
                    y += parent.content_offset;
                }
                if let Some(scroll) = self.scrolls.get(&parent.node())
                    && matches!(parent.source, Source::Element(_))
                {
                    x -= scroll.x;
                    y -= scroll.y;
                }
            }
        }
        Some(Area::new(x, y, size.width, size.height))
    }

    /// The top left corner of the text in a box.
    pub(crate) fn text_origin(&self, id: BoxId) -> Option<(f32, f32)> {
        let area = self.box_area(id)?;
        let layout_box = &self.tree[id];
        let layout = &layout_box.layout;
        let scroll = self
            .scrolls
            .get(&layout_box.node())
            .copied()
            .unwrap_or(Point::ZERO);
        Some((
            area.left + layout.border.left + layout.padding.left - scroll.x,
            area.top + layout.border.top + layout.padding.top + layout_box.content_offset
                - scroll.y,
        ))
    }

    pub(crate) fn area_of(&self, node: NodeId) -> Option<Area> {
        if let Some(id) = self.tree.of_node(node) {
            return self.box_area(id);
        }
        // An element that flows with text: look through the boxes with text for it.
        self.tree.inline_boxes().find_map(|id| {
            let content = self.tree[id].inline()?;
            let element = content
                .elements
                .iter()
                .position(|element| element.node == node)?;
            let (x, y) = self.text_origin(id)?;
            let parts = content
                .lines
                .iter()
                .flat_map(|line| &line.parts)
                .filter(|part| part.element == element)
                .map(|part| Area::new(x + part.x, y + part.y, part.width, part.height));
            parts.reduce(Area::union)
        })
    }

    /// Where an element is in the window, as of the last frame. `None` when it is not drawn.
    pub fn bounds_of(&self, node: NodeId) -> Option<Bounds<Pixels>> {
        self.area_of(node).map(|area| area.bounds())
    }

    /// The sizes of an element as of the last frame. `None` when it is not drawn.
    pub fn sizes_of(&self, node: NodeId) -> Option<Sizes> {
        let Some(id) = self.tree.of_node(node) else {
            let size = self.bounds_of(node)?.size;
            return Some(Sizes {
                client: size,
                content: size,
                scroll: size,
            });
        };
        let layout_box = &self.tree[id];
        let layout = &layout_box.layout;
        let client = layout.size - layout.border.sum_axes();
        let content = client - layout.padding.sum_axes();
        let whole = layout_box.scroll_size;
        let sizes = |it: Size<f32>| size(px(it.width.max(0.0)), px(it.height.max(0.0)));
        Some(Sizes {
            client: sizes(client),
            content: sizes(content),
            scroll: sizes(Size {
                width: whole.width.max(client.width),
                height: whole.height.max(client.height),
            }),
        })
    }

    /// How far an element is scrolled.
    pub fn scroll_offset_of(&self, node: NodeId) -> gpui::Point<Pixels> {
        let offset = self.scrolls.get(&node).copied().unwrap_or(Point::ZERO);
        point(px(offset.x), px(offset.y))
    }

    /// The text that is selected in the view.
    pub fn selected_text(&self) -> String {
        self.selection.text(&self.tree)
    }

    fn measure(&mut self, width: Option<f32>, window: &mut Window) -> Size<f32> {
        let width = width.filter(|_| self.sizing != Sizing::Hug);
        let available = Size {
            width: width.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
            height: AvailableSpace::MaxContent,
        };
        self.lay_out(available, window)
    }

    fn prepaint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Prepainted {
        self.has_moved |= self.area != bounds.into();
        self.area = bounds.into();
        self.focus_as_asked(window, cx);
        self.measure_replaced(window, cx);
        self.lay_out(self.available_in(bounds), window);
        let clip = self.area.intersect(window.content_mask().bounds.into());
        let selection_color = cx.theme().colors.selection;
        let system = window.text_system().clone();
        let list = Painter {
            tree: &self.tree,
            scrolls: &self.scrolls,
            selected: &self.selection.ranges,
            selection_color,
            system: &system,
            text: &mut self.text,
            list: DisplayList::default(),
            order: Vec::new(),
            sequence: 0,
        }
        .paint(self.area, clip);
        self.draw_svgs(&list, cx);
        self.show_dragged(window, cx);
        let controls = self.controls(&list, window, cx);
        let hitbox = match self.page {
            Some(_) => window.insert_hitbox(list.extent().bounds(), HitboxBehavior::BlockMouse),
            None => window.insert_hitbox(bounds, HitboxBehavior::Normal),
        };
        self.hitbox = Some((window.window_handle().window_id(), hitbox.clone()));
        self.request_tooltip(window, cx);
        self.list = Rc::new(list);
        if std::mem::take(&mut self.has_moved) {
            cx.emit(LayoutChanged);
        }
        Prepainted {
            list: self.list.clone(),
            controls,
            hitbox,
        }
    }

    /// The box that the user drags, and where the corner of its picture is.
    fn dragged_box(&self, window: &Window, cx: &App) -> Option<(BoxId, Point<f32>)> {
        let node = self.document.read(cx).document().dragged()?;
        let grab = self.pointer.drag?.grab;
        let position = window.mouse_position();
        let corner = Point {
            x: f32::from(position.x) - grab.x,
            y: f32::from(position.y) - grab.y,
        };
        Some((self.tree.of_node(node)?, corner))
    }

    /// Where the picture of the element shows that the user drags.
    pub fn dragged_bounds(&self, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
        let (id, corner) = self.dragged_box(window, cx)?;
        let size = self.tree[id].layout.size;
        Some(Area::new(corner.x, corner.y, size.width, size.height).bounds())
    }

    /// Whether the pointer is on the view and nothing covers it there.
    pub(crate) fn is_hovered(&self, window: &Window) -> bool {
        self.hitbox.as_ref().is_some_and(|(drawn_in, hitbox)| {
            *drawn_in == window.window_handle().window_id() && hitbox.is_hovered(window)
        })
    }

    /// Paints the element that the user drags again where the pointer holds it, also outside of
    /// the view.
    fn show_dragged(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, corner)) = self.dragged_box(window, cx) else {
            return;
        };
        let size = window.viewport_size();
        let clip = Area::new(0.0, 0.0, size.width.into(), size.height.into());
        let system = window.text_system().clone();
        let painter = Painter {
            tree: &self.tree,
            scrolls: &self.scrolls,
            selected: &SelectedRanges::default(),
            selection_color: gpui::transparent_black(),
            system: &system,
            text: &mut self.text,
            list: DisplayList::default(),
            order: Vec::new(),
            sequence: 0,
        };
        let (view, items) = (cx.entity(), painter.paint_box(id, corner, clip));
        let mut picture = canvas(
            |_, _, _| {},
            // Its fields show nothing.
            move |_, (), window, cx| paint_items(&view, &items, &mut [], window, cx),
        )
        .into_any_element();
        picture.layout_as_root(gpui::AvailableSpace::min_size(), window, cx);
        window.defer_draw(picture, gpui::Point::default(), 0, None);
    }

    fn available_in(&self, bounds: Bounds<Pixels>) -> Size<AvailableSpace> {
        Size {
            width: match self.sizing {
                Sizing::Fill | Sizing::Fit => AvailableSpace::Definite(bounds.size.width.into()),
                Sizing::Hug => AvailableSpace::MaxContent,
            },
            height: match self.sizing {
                Sizing::Fill => AvailableSpace::Definite(bounds.size.height.into()),
                Sizing::Fit | Sizing::Hug => AvailableSpace::MaxContent,
            },
        }
    }

    fn draw_svgs(&mut self, list: &DisplayList, cx: &mut Context<Self>) {
        for item in &list.items {
            let ItemKind::Svg { node, .. } = item.kind else {
                continue;
            };
            if self.svgs.contains_key(&node) {
                continue;
            }
            let document = self.document.read(cx).document();
            let element = document.element(node);
            let icon = element
                .filter(|element| element.children.is_empty())
                .and_then(|element| element.attribute("data-icon"))
                .map(str::to_owned);
            let source = match &icon {
                Some(icon) => match self.resources.icon(icon) {
                    Some(bytes) => SvgSource {
                        bytes,
                        paint: SvgPaint::Text,
                    },
                    None => {
                        let unsupported = Unsupported::Icon(icon.clone().into());
                        self.document
                            .update(cx, |document, _| document.report(unsupported));
                        continue;
                    }
                },
                None => self
                    .document
                    .update(cx, |document, _| svg::write(document, node)),
            };
            let name = format!("dom-view/{:x}.svg", gpui::hash(&source.bytes)).into();
            self.svgs.insert(node, Rc::new(DrawnSvg { name, source }));
        }
    }

    /// Prepares the controls of ours that are on screen, and what a reader hears around them.
    fn controls(
        &mut self,
        list: &DisplayList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Option<AnyElement>> {
        let nodes: Vec<_> = list.controls.iter().map(|place| place.node).collect();
        let mut passages = self.passages(&nodes, window, cx).into_iter();
        // A reader goes through the elements in the order in which they are prepared.
        let mut tell_next = |window: &mut Window, cx: &mut Context<Self>| {
            if let Some(mut passage) = passages.next().flatten() {
                let size = gpui::AvailableSpace::min_size();
                passage.prepaint_as_root(gpui::Point::default(), size, window, cx);
            }
        };
        let controls = list
            .controls
            .iter()
            .map(|place| {
                tell_next(window, cx);
                self.control(place, window, cx)
            })
            .collect();
        tell_next(window, cx);
        controls
    }

    fn control(
        &mut self,
        place: &ControlPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let document = self.document.clone();
        let node = place.node;
        let mut element = match place.kind {
            ControlKind::Text { has_lines } => {
                let element = document.read(cx).document().element(node)?.clone();
                let styles = document.update(cx, |document, _| document.style(node))?;
                let placeholder = styles.placeholder.as_deref();
                let styles = (&*place.style, placeholder);
                self.fields
                    .element(node, has_lines, &element, styles, window, cx)
            }
            kind => control::element(kind, node, &document, Some(place.style.css_color), cx)?,
        };
        let bounds = place.area.bounds();
        let mask = gpui::ContentMask {
            bounds: place.clip.bounds(),
        };
        window.with_content_mask(Some(mask), |window| {
            element.prepaint_as_root(
                bounds.origin,
                bounds.size.map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
        });
        Some(element)
    }

    fn request_tooltip(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tooltip) = &self.tooltip else {
            return;
        };
        let view = cx.weak_entity();
        let node = tooltip.node;
        let shown = Tooltip::new(tooltip.text.clone()).build()(window, cx);
        let mouse_position = window.mouse_position();
        window.set_tooltip(AnyTooltip {
            view: shown,
            mouse_position,
            check_visible_and_update: Rc::new(move |_, _, cx| {
                view.read_with(cx, |view, _| {
                    view.tooltip
                        .as_ref()
                        .is_some_and(|tooltip| tooltip.node == node)
                })
                .unwrap_or(false)
            }),
        });
    }

    /// Gives the focus to what the plugin gave it to, or takes it away.
    fn focus_as_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.follows_focus) {
            return;
        }
        let focused = self.document.read(cx).document().focused();
        let own = self.document.read(cx).interaction().focused;
        let own = own.filter(|node| self.holds(*node, cx));
        let Some(node) = focused else {
            if own.is_some() {
                cx.defer_in(window, |view, window, cx| {
                    window.focus(&view.focus, cx);
                    view.focus_node(None, false, cx);
                });
            }
            return;
        };
        if own == focused || !self.holds(node, cx) {
            return;
        }
        let has_field = self.tree.of_node(node).is_some_and(|id| {
            matches!(
                self.tree[id].content,
                Content::Control(ControlKind::Text { .. })
            )
        });
        match self.fields.editor(node) {
            Some(editor) => {
                let focus = editor.focus_handle(cx);
                if !focus.is_focused(window) {
                    cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
                }
            }
            None if has_field => {
                // The field is made when it is drawn for the first time, which is in this frame.
                self.follows_focus = true;
                cx.defer_in(window, |_, _, cx| cx.notify());
            }
            None => cx.defer_in(window, move |view, window, cx| {
                window.focus(&view.focus, cx);
                view.focus_node(Some(node), true, cx);
            }),
        }
    }

    /// Whether a node is drawn by this view.
    pub(crate) fn holds(&self, node: NodeId, cx: &App) -> bool {
        let document = self.document.read(cx).document();
        let mut node = node;
        while node != self.root {
            let Some(parent) = document.get(node).map(|node| node.parent) else {
                return false;
            };
            let is_elsewhere = self.page.is_some_and(|page| {
                parent == page.body && document.element(node).is_some_and(page.is_drawn_elsewhere)
            });
            if is_elsewhere {
                return false;
            }
            node = parent;
        }
        true
    }

    /// The text of a box that shows, for tests and assistive technology.
    pub fn text(&self) -> String {
        self.tree
            .inline_boxes()
            .filter_map(|id| Some(self.tree[id].inline()?.text.replace('\u{fffc}', "")))
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn is_same_kind(tree: &BoxTree, id: BoxId, styles: &NodeStyles) -> bool {
    let layout_box = &tree[id];
    let (old, new) = (&layout_box.style, &styles.own);
    old.display == new.display
        && old.is_out_of_flow() == new.is_out_of_flow()
        && old.is_positioned() == new.is_positioned()
}

impl Focusable for DomView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DomView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        DomElement { view: cx.entity() }
    }
}

struct DomElement {
    view: Entity<DomView>,
}

pub(crate) struct Prepainted {
    list: Rc<DisplayList>,
    controls: Vec<Option<AnyElement>>,
    hitbox: Hitbox,
}

impl Element for DomElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        let id: EntityId = self.view.entity_id();
        Some(ElementId::from(("dom-view", id)))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let sizing = self.view.read(cx).sizing;
        let mut style = Style::default();
        if sizing != Sizing::Hug {
            style.size.width = relative(1.0).into();
        }
        if sizing == Sizing::Fill {
            style.size.height = relative(1.0).into();
            style.flex_grow = 1.0;
            style.min_size.height = px(0.0).into();
            return (window.request_layout(style, [], cx), ());
        }
        // Controls are elements of GPUI, which cannot lay them out while it asks for our size.
        self.view
            .update(cx, |view, cx| view.measure_replaced(window, cx));
        let view = self.view.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                gpui::AvailableSpace::MinContent | gpui::AvailableSpace::MaxContent => None,
            });
            let content = view.update(cx, |view, _| view.measure(width.map(f32::from), window));
            let width = match sizing {
                Sizing::Hug => px(content.width.ceil()),
                Sizing::Fill | Sizing::Fit => width.unwrap_or_default(),
            };
            size(width, px(content.height.ceil()))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepainted {
        let focus = self.view.read(cx).focus.clone();
        window.set_focus_handle(&focus, cx);
        self.view
            .update(cx, |view, cx| view.prepaint(bounds, window, cx))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        prepainted: &mut Prepainted,
        window: &mut Window,
        cx: &mut App,
    ) {
        paint_items(
            &self.view,
            &prepainted.list.items,
            &mut prepainted.controls,
            window,
            cx,
        );
        let is_over = prepainted.hitbox.is_hovered(window);
        for thumb in self.view.read(cx).thumbs(is_over, window, cx) {
            window.paint_quad(thumb);
        }
        DomView::listen(&self.view, &prepainted.hitbox, window, cx);
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Group)
    }

    fn a11y_synthetic_children(&mut self, _: &mut Prepainted, builder: &mut A11ySubtreeBuilder) {
        // What shows the view has the name. An element cannot have this role.
        builder.parent_node().set_role(Role::GenericContainer);
    }
}

fn paint_items(
    view: &Entity<DomView>,
    items: &[Item],
    controls: &mut [Option<AnyElement>],
    window: &mut Window,
    cx: &mut App,
) {
    for item in items {
        let mask = gpui::ContentMask {
            bounds: item.clip.bounds(),
        };
        let opacity = item.opacity;
        let kind = &item.kind;
        window.with_content_mask(Some(mask), |window| match kind {
            ItemKind::Quad(quad) => window.paint_quad((**quad).clone()),
            ItemKind::Shadows {
                area,
                radii,
                shadows,
            } => window.paint_drop_shadows(area.bounds(), *radii, shadows),
            ItemKind::Text { line, x, baseline } => {
                let origin = point(px(*x), px(*baseline) - line.ascent);
                let height = line.ascent + line.descent;
                let align = gpui::TextAlign::Left;
                if let Err(error) = line.paint(origin, height, align, None, window, cx) {
                    log::error!("cannot paint the text of a plugin: {error:#}");
                }
            }
            ItemKind::Svg {
                node,
                area,
                color,
                turn,
                scale,
            } => {
                let Some(svg) = view.read(cx).svgs.get(node).cloned() else {
                    return;
                };
                let color = match svg.source.paint {
                    SvgPaint::Text => Some(*color),
                    SvgPaint::One(color) => Some(color),
                    SvgPaint::Many => None,
                };
                let color = color.map(|color| color.opacity(opacity));
                paint_svg(&svg, *area, color, (*turn, *scale), window, cx);
            }
            ItemKind::Image {
                node,
                area,
                radii,
                fit,
            } => {
                let image = view.read(cx).images.get(node).cloned();
                if let Some(image) = image {
                    paint_image(image, *area, *radii, *fit, window);
                }
            }
            ItemKind::Control(index) => {
                if let Some(Some(control)) = controls.get_mut(*index) {
                    control.paint(window, cx);
                }
            }
        });
    }
}

fn paint_svg(
    svg: &DrawnSvg,
    area: Area,
    color: Option<gpui::Hsla>,
    (turn, mut zoom): (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let mut bounds = area.bounds();
    if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
        return;
    }
    let result = if let Some(color) = color {
        let pixels = bounds.size.scale(window.scale_factor());
        let scale = drawing_scale(pixels.width.as_f32(), pixels.height.as_f32());
        if scale < 1. {
            let small = bounds.size.map(|side| side * scale);
            bounds = gpui::Bounds::centered_at(bounds.center(), small);
            zoom /= scale;
        }
        let center = bounds.center().scale(window.scale_factor());
        let mut transformation = TransformationMatrix::unit();
        if turn != 0.0 || zoom != 1.0 {
            transformation = transformation
                .translate(center)
                .rotate(Radians(turn))
                .scale(size(zoom, zoom))
                .translate(center.map(|value| -value));
        }
        let (name, bytes) = (svg.name.clone(), &*svg.source.bytes);
        window.paint_svg(bounds, name, Some(bytes), transformation, color, cx)
    } else {
        match window.use_asset::<SvgLoader>(&svg.source.bytes, cx) {
            Some(Ok(image)) => {
                window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
            }
            Some(Err(problem)) => {
                log::debug!("an SVG of a plugin cannot be shown: {problem:?}");
                return;
            }
            None => return,
        }
    };
    if let Err(error) = result {
        log::warn!("cannot draw an SVG of a plugin: {error:#}");
    }
}

fn paint_image(
    image: Arc<RenderImage>,
    area: Area,
    radii: Corners<Pixels>,
    fit: ObjectFit,
    window: &mut Window,
) {
    let fit = match fit {
        ObjectFit::Fill => gpui::ObjectFit::Fill,
        ObjectFit::Contain => gpui::ObjectFit::Contain,
        ObjectFit::Cover => gpui::ObjectFit::Cover,
        ObjectFit::None => gpui::ObjectFit::None,
        ObjectFit::ScaleDown => gpui::ObjectFit::ScaleDown,
    };
    let bounds = area.bounds();
    let image_bounds = fit.get_bounds(bounds, image.size(0));
    if let Err(error) = window.paint_image(bounds, image_bounds, radii, image, 0, false) {
        log::warn!("cannot draw a picture of a plugin: {error:#}");
    }
}

/// Finds which part of a piece of text a word is.
pub(crate) fn word_at(text: &str, offset: usize) -> Range<usize> {
    let is_word = |character: &char| character.is_alphanumeric() || matches!(character, '_' | '\'');
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(character))
        .last()
        .map_or(offset, |(index, _)| index);
    let end = text[offset..]
        .char_indices()
        .find(|(_, character)| !is_word(character))
        .map_or(text.len(), |(index, _)| offset + index);
    start..end
}

impl BoxTree {
    /// The boxes with text, in the order of the document.
    pub(crate) fn inline_boxes(&self) -> impl Iterator<Item = BoxId> {
        let mut pending: Vec<BoxId> = self.root().into_iter().collect();
        std::iter::from_fn(move || {
            while let Some(id) = pending.pop() {
                let layout_box = &self[id];
                pending.extend(layout_box.children.iter().rev());
                if layout_box.inline().is_some() {
                    return Some(id);
                }
            }
            None
        })
    }
}
