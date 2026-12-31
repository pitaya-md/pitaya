//! The boxes that a part of the document makes. Text has no box of its own: it is the content of
//! the box that it flows in.

use std::{ops::Index, rc::Rc, sync::Arc};

use css::{Content as CssContent, ContentItem};
use plugin_host::dom::{Element, Namespace, NodeId, NodeKind};
use rustc_hash::{FxHashMap, FxHashSet};
use taffy::{Cache, Dimension, Layout, Position, Size};

use crate::{
    Unsupported,
    area::Area,
    control::{ControlKind, button_title},
    document::PluginDocument,
    inline::{InlineBuilder, InlineContent},
    style::{BoxStyle, Display, LayoutStyle, ListMarker, NodeStyles},
};

/// Boxes further inside than this are not drawn, because layout calls itself for each level.
const MAX_DEPTH: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct BoxId(u32);

impl From<BoxId> for taffy::NodeId {
    fn from(id: BoxId) -> Self {
        Self::from(u64::from(id.0))
    }
}

impl From<taffy::NodeId> for BoxId {
    fn from(id: taffy::NodeId) -> Self {
        Self(u64::from(id) as u32)
    }
}

/// What a box is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Element(NodeId),
    /// `::before` or `::after` of an element.
    Pseudo(NodeId),
    /// Around something in the element that needs a box of another kind.
    Anonymous(NodeId),
}

impl Source {
    pub(crate) fn node(self) -> NodeId {
        match self {
            Self::Element(node) | Self::Pseudo(node) | Self::Anonymous(node) => node,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Content {
    /// Boxes below each other, or the items of a flex or grid container.
    Boxes,
    /// The children are the boxes among the text.
    Inline(Box<InlineContent>),
    Table,
    Image,
    Svg,
    Control(ControlKind),
    /// An element that cannot be drawn. Its name shows in its place.
    Unsupported(Arc<str>),
}

#[derive(Debug)]
pub(crate) struct LayoutBox {
    pub(crate) source: Source,
    pub(crate) style: Rc<BoxStyle>,
    /// What `display` comes to where the box is.
    pub(crate) display: Display,
    pub(crate) parent: Option<BoxId>,
    pub(crate) children: Vec<BoxId>,
    pub(crate) content: Content,
    /// The number of a list item.
    pub(crate) ordinal: i32,
    /// How many columns and rows a cell takes, or how many columns a `<col>` stands for.
    pub(crate) span: (u16, u16),
    pub(crate) cache: Cache,
    pub(crate) layout: Layout,
    /// Boxes out of the flow that are placed from the corner of this one.
    pub(crate) hoisted: Vec<BoxId>,
    /// The box that has this one among its `hoisted`.
    pub(crate) hoisted_in: Option<BoxId>,
    /// What layout works with when it is not what the style says.
    layout_style: Option<Box<LayoutStyle>>,
    /// The size of an image or control when no style gives it one.
    pub(crate) natural_size: Option<Size<f32>>,
    /// The size that `width` and `height` of the element ask for, below any style.
    size_hint: Size<Dimension>,
    /// What the box and everything in it covers, from the corner of the box.
    pub(crate) ink: Area,
    /// The size of the content, from inside of the border.
    pub(crate) scroll_size: Size<f32>,
    /// How far down the content starts because of its alignment in a box that is higher.
    pub(crate) content_offset: f32,
    is_live: bool,
}

impl LayoutBox {
    pub(crate) fn layout_style(&self) -> &LayoutStyle {
        self.layout_style.as_deref().unwrap_or(&self.style.layout)
    }

    /// Whether layout sees only its size, as of an image.
    pub(crate) fn is_replaced(&self) -> bool {
        matches!(
            self.content,
            Content::Image | Content::Svg | Content::Control(_) | Content::Unsupported(_)
        )
    }

    fn follow_style(&mut self) {
        self.layout_style = self.is_replaced().then(|| {
            let layout = self.style.layout.clone();
            let own = |own: Dimension, hint| if own.is_auto() { hint } else { own };
            let size = Size {
                width: own(layout.size.width, self.size_hint.width),
                height: own(layout.size.height, self.size_hint.height),
            };
            let mut layout = LayoutStyle {
                item_is_replaced: true,
                size,
                ..layout
            };
            // Our controls have one size, and no box around them.
            if let Content::Control(kind) = self.content
                && kind.is_ours()
            {
                let plain = LayoutStyle::default();
                layout.padding = plain.padding;
                layout.border = plain.border;
                layout.size.height = Dimension::auto();
                layout.min_size.height = plain.min_size.height;
                layout.max_size.height = plain.max_size.height;
                if !kind.is_flexible() {
                    layout.size.width = Dimension::auto();
                    layout.min_size.width = plain.min_size.width;
                    layout.max_size.width = plain.max_size.width;
                    layout.flex_grow = 0.0;
                }
                layout.flex_shrink = if kind.is_flexible() { 1.0 } else { 0.0 };
            }
            Box::new(layout)
        });
    }

    pub(crate) fn inline(&self) -> Option<&InlineContent> {
        match &self.content {
            Content::Inline(content) => Some(content),
            _ => None,
        }
    }

    pub(crate) fn node(&self) -> NodeId {
        self.source.node()
    }
}

/// The whole page of a document, of which other views draw a part.
#[derive(Clone, Copy)]
pub(crate) struct Page {
    pub(crate) body: NodeId,
    pub(crate) is_drawn_elsewhere: fn(&Element) -> bool,
}

/// The boxes of one view, below the box of its root.
#[derive(Default)]
pub(crate) struct BoxTree {
    page: Option<Page>,
    /// Places of removed boxes stay, empty, until another takes them.
    boxes: Vec<LayoutBox>,
    free: Vec<BoxId>,
    by_node: FxHashMap<NodeId, BoxId>,
    root: Option<BoxId>,
    /// Images and controls whose own size is not known yet.
    pub(crate) unsized_boxes: Vec<BoxId>,
}

impl Index<BoxId> for BoxTree {
    type Output = LayoutBox;

    fn index(&self, id: BoxId) -> &LayoutBox {
        &self.boxes[id.0 as usize]
    }
}

impl BoxId {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

impl BoxTree {
    /// For each box how many come before it in the document.
    pub(crate) fn order(&self) -> Vec<u32> {
        let mut order = vec![0; self.boxes.len()];
        let mut waiting: Vec<_> = self.root.into_iter().collect();
        let mut count = 0;
        while let Some(id) = waiting.pop() {
            order[id.index()] = count;
            count += 1;
            waiting.extend(self[id].children.iter().rev());
        }
        order
    }

    pub(crate) fn root(&self) -> Option<BoxId> {
        self.root
    }

    pub(crate) fn get(&self, id: BoxId) -> Option<&LayoutBox> {
        self.boxes
            .get(id.0 as usize)
            .filter(|layout_box| layout_box.is_live)
    }

    pub(crate) fn get_mut(&mut self, id: BoxId) -> &mut LayoutBox {
        &mut self.boxes[id.0 as usize]
    }

    /// The box of an element. One that flows with text has none.
    pub(crate) fn of_node(&self, node: NodeId) -> Option<BoxId> {
        self.by_node.get(&node).copied()
    }

    fn add(&mut self, new: LayoutBox) -> BoxId {
        match self.free.pop() {
            Some(id) => {
                self.boxes[id.0 as usize] = new;
                id
            }
            None => {
                self.boxes.push(new);
                BoxId(self.boxes.len() as u32 - 1)
            }
        }
    }

    /// Removes a box with everything in it that has not moved elsewhere.
    fn remove(&mut self, id: BoxId) {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let removed = self.get_mut(id);
            if !std::mem::replace(&mut removed.is_live, false) {
                continue;
            }
            let (source, children) = (removed.source, std::mem::take(&mut removed.children));
            removed.content = Content::Boxes;
            self.free.push(id);
            if let Source::Element(node) = source
                && self.by_node.get(&node) == Some(&id)
            {
                self.by_node.remove(&node);
            }
            pending.extend(children.into_iter().filter(|child| {
                self.get(*child)
                    .is_some_and(|child| child.parent == Some(id))
            }));
        }
    }

    /// Makes the box and everything around it be laid out again.
    pub(crate) fn invalidate(&mut self, id: BoxId) {
        let mut next = Some(id);
        while let Some(id) = next {
            let layout_box = self.get_mut(id);
            layout_box.cache.clear();
            next = layout_box.parent;
        }
    }

    /// The nearest box that an element is in, or its own.
    pub(crate) fn around(&self, document: &PluginDocument, node: NodeId) -> Option<BoxId> {
        let mut next = Some(node);
        while let Some(node) = next {
            if let Some(id) = self.of_node(node) {
                return Some(id);
            }
            next = document.document().get(node).map(|node| node.parent);
        }
        None
    }

    fn depth(&self, id: BoxId) -> usize {
        std::iter::successors(Some(id), |id| self[*id].parent).count()
    }

    /// Makes the boxes of what a page has besides the parts that are drawn elsewhere.
    pub(crate) fn build_page(&mut self, document: &mut PluginDocument, page: Page) {
        *self = Self {
            page: Some(page),
            ..Self::default()
        };
        let Some(styles) = document.style(page.body) else {
            return;
        };
        let style = BoxStyle {
            takes_pointer: false,
            ..styles.own.anonymous(Display::Block)
        };
        let mut builder = Builder {
            tree: self,
            document,
        };
        let id = builder.new_box(Source::Element(page.body), Rc::new(style), Display::Block);
        builder.tree.by_node.insert(page.body, id);
        builder.fill(id, 0);
        self.root = Some(id);
    }

    /// Whether the box of the element stands for the page, which has none of the element's style.
    pub(crate) fn is_page(&self, node: NodeId) -> bool {
        self.page.is_some_and(|page| page.body == node)
    }

    /// Makes the page as large as the window. The app's own parts fill it, so that what flows
    /// comes after them, out of sight, and only what has a position shows.
    pub(crate) fn fit_page(&mut self, window: Size<f32>) {
        let Some(root) = self.root.filter(|_| self.page.is_some()) else {
            return;
        };
        let layout_box = self.get_mut(root);
        let mut layout = LayoutStyle {
            position: Position::Relative,
            box_sizing: taffy::BoxSizing::BorderBox,
            size: window.map(Dimension::length),
            ..layout_box.style.layout.clone()
        };
        layout.padding.top = taffy::LengthPercentage::length(window.height);
        layout_box.layout_style = Some(Box::new(layout));
    }

    /// Makes all boxes of an element.
    pub(crate) fn build(&mut self, document: &mut PluginDocument, root: NodeId) {
        *self = Self::default();
        let Some(styles) = document.style(root) else {
            return;
        };
        if styles.own.display == Display::None {
            return;
        }
        let display = styles.own.display.blockified();
        self.root = Builder {
            tree: self,
            document,
        }
        .element_box(root, &styles, display, 0);
    }

    /// Makes the boxes in an element follow its children. Those of children that stay are kept
    /// with their layout.
    pub(crate) fn rebuild_children(&mut self, document: &mut PluginDocument, id: BoxId) {
        let depth = self.depth(id);
        Builder {
            tree: self,
            document,
        }
        .fill(id, depth);
        self.invalidate(id);
    }

    pub(crate) fn set_style(&mut self, id: BoxId, style: Rc<BoxStyle>) {
        let layout_box = self.get_mut(id);
        layout_box.style = style;
        layout_box.follow_style();
    }
}

struct Builder<'a> {
    tree: &'a mut BoxTree,
    document: &'a mut PluginDocument,
}

/// The children of one box while they are collected.
struct Collected {
    boxes: Vec<BoxId>,
    run: InlineBuilder,
    /// The boxes among the text of the run.
    run_boxes: Vec<BoxId>,
    /// Whether each child is an item of a flex or grid container.
    has_items: bool,
    /// The box that the children are of, for the text in it.
    owner: NodeId,
    style: Rc<BoxStyle>,
}

impl Builder<'_> {
    fn element(&self, node: NodeId) -> Option<&Element> {
        self.document.document().element(node)
    }

    fn new_box(&mut self, source: Source, style: Rc<BoxStyle>, display: Display) -> BoxId {
        self.tree.add(LayoutBox {
            source,
            style,
            display,
            parent: None,
            children: Vec::new(),
            content: Content::Boxes,
            ordinal: 0,
            span: (1, 1),
            cache: Cache::new(),
            layout: Layout::new(),
            hoisted: Vec::new(),
            hoisted_in: None,
            layout_style: None,
            natural_size: None,
            size_hint: Size::auto(),
            ink: Area::default(),
            scroll_size: Size::ZERO,
            content_offset: 0.0,
            is_live: true,
        })
    }

    /// The box of an element, which is the one that it has unless it is of another kind now.
    fn element_box(
        &mut self,
        node: NodeId,
        styles: &NodeStyles,
        display: Display,
        depth: usize,
    ) -> Option<BoxId> {
        if depth > MAX_DEPTH {
            self.document
                .report(Unsupported::Element("elements in too many others".into()));
            return None;
        }
        if let Some(id) = self.tree.of_node(node) {
            let existing = self.tree.get_mut(id);
            if existing.display == display {
                if !Rc::ptr_eq(&existing.style, &styles.own) {
                    existing.style = styles.own.clone();
                    self.fill(id, depth);
                    self.tree.get_mut(id).cache.clear();
                }
                return Some(id);
            }
        }
        let id = self.new_box(Source::Element(node), styles.own.clone(), display);
        self.tree.by_node.insert(node, id);
        self.fill(id, depth);
        Some(id)
    }

    /// Gives a box its content and children.
    fn fill(&mut self, id: BoxId, depth: usize) {
        let Source::Element(node) = self.tree[id].source else {
            return;
        };
        self.read_spans(id, node);
        let content = self.replaced_content(node);
        if let Some(content) = content {
            self.tree.get_mut(id).size_hint = self.size_hint(node);
            self.replace_children(id, Vec::new(), content);
            return;
        }
        let mut nodes = self.document.document().children(node).to_vec();
        if let Some(page) = self.tree.page.filter(|page| page.body == node) {
            nodes.retain(|node| !self.element(*node).is_some_and(page.is_drawn_elsewhere));
        }
        let Some(styles) = self.document.style(node) else {
            return;
        };
        match self.tree[id].display {
            Display::Table | Display::InlineTable => {
                let children = self.table_parts(node, &nodes, &styles.own, depth);
                self.replace_children(id, children, Content::Table);
            }
            Display::RowGroup | Display::HeaderGroup | Display::FooterGroup => {
                let children = self.rows(node, &nodes, &styles.own, depth);
                self.replace_children(id, children, Content::Boxes);
            }
            Display::Row => {
                let children = self.cells(node, &nodes, &styles.own, depth);
                self.replace_children(id, children, Content::Boxes);
            }
            Display::Column | Display::ColumnGroup => {
                self.replace_children(id, Vec::new(), Content::Boxes);
            }
            _ => self.fill_with_flow(id, node, &nodes, &styles, depth),
        }
    }

    fn read_spans(&mut self, id: BoxId, node: NodeId) {
        let read = |name: &str| {
            let element = self.element(node)?;
            let number: u16 = element.attribute(name)?.trim().parse().ok()?;
            Some(number.clamp(1, 1_000))
        };
        let columns = read("colspan").or_else(|| read("span"));
        let span = (columns.unwrap_or(1), read("rowspan").unwrap_or(1));
        self.tree.get_mut(id).span = span;
    }

    fn size_hint(&self, node: NodeId) -> Size<Dimension> {
        let read = |name: &str| {
            let element = self.element(node)?;
            if !matches!(&*element.tag, "img" | "svg" | "canvas" | "video" | "iframe") {
                return None;
            }
            let length = element.attribute(name)?.trim();
            match length.strip_suffix('%') {
                Some(percent) => Some(Dimension::percent(percent.parse::<f32>().ok()? / 100.0)),
                None => {
                    let px = length.strip_suffix("px").unwrap_or(length);
                    Some(Dimension::length(px.parse().ok()?))
                }
            }
        };
        Size {
            width: read("width").unwrap_or(Dimension::auto()),
            height: read("height").unwrap_or(Dimension::auto()),
        }
    }

    fn replaced_content(&mut self, node: NodeId) -> Option<Content> {
        let element = self.element(node)?;
        match element.namespace {
            Namespace::Svg => return Some(Content::Svg),
            Namespace::MathMl => {
                let tag = element.tag.clone();
                self.document
                    .report(Unsupported::Element(tag.to_string().into()));
                return Some(Content::Unsupported(tag));
            }
            Namespace::Html => {}
        }
        match ControlKind::of(element) {
            Some(ControlKind::Button) => {
                let title = button_title(element);
                let style = self.document.style(node)?.own.clone();
                let mut run = InlineBuilder::new();
                run.text(node, &style, &title);
                return Some(Content::Inline(Box::new(run.finish())));
            }
            Some(control) => {
                self.report_input(node);
                return Some(Content::Control(control));
            }
            None => {}
        }
        match &*element.tag {
            "img" => Some(Content::Image),
            "canvas" | "video" | "audio" | "iframe" | "object" | "embed" | "webview" => {
                let tag = element.tag.clone();
                self.document
                    .report(Unsupported::Element(tag.to_string().into()));
                Some(Content::Unsupported(tag))
            }
            _ => None,
        }
    }

    /// Names the kinds of input that are only a field for text here.
    fn report_input(&mut self, node: NodeId) {
        let Some(element) = self
            .element(node)
            .filter(|element| &*element.tag == "input")
        else {
            return;
        };
        let kind = element.attribute("type").unwrap_or("text");
        if matches!(
            kind,
            "color" | "date" | "datetime-local" | "month" | "time" | "week"
        ) {
            let unsupported = Unsupported::Attribute {
                element: "input".into(),
                attribute: format!("type={kind}").into(),
            };
            self.document.report(unsupported);
        }
    }

    fn replace_children(&mut self, id: BoxId, children: Vec<BoxId>, content: Content) {
        for child in &children {
            self.tree.get_mut(*child).parent = Some(id);
        }
        let layout_box = self.tree.get_mut(id);
        let old = std::mem::replace(&mut layout_box.children, children);
        layout_box.content = content;
        layout_box.content_offset = 0.0;
        layout_box.natural_size = None;
        layout_box.follow_style();
        if layout_box.is_replaced() {
            self.tree.unsized_boxes.push(id);
        }
        let layout_box = self.tree.get_mut(id);
        layout_box.hoisted.clear();
        let kept: FxHashSet<BoxId> = self.tree[id].children.iter().copied().collect();
        for child in old {
            let is_ours = self
                .tree
                .get(child)
                .is_some_and(|child| child.parent == Some(id));
            if is_ours && !kept.contains(&child) {
                self.tree.remove(child);
            }
        }
        self.number_items(id);
    }

    /// Counts the items of a list.
    fn number_items(&mut self, id: BoxId) {
        let attribute = |node: NodeId, name: &str| {
            let element = self.document.document().element(node)?;
            element.attribute(name)?.trim().parse::<i32>().ok()
        };
        let list = self.tree[id].node();
        let mut next = attribute(list, "start").unwrap_or(1);
        for child in self.tree[id].children.clone() {
            let item = &self.tree[child];
            if item.display != Display::ListItem {
                continue;
            }
            let ordinal = attribute(item.node(), "value").unwrap_or(next);
            self.tree.get_mut(child).ordinal = ordinal;
            next = ordinal.saturating_add(1);
        }
    }

    fn fill_with_flow(
        &mut self,
        id: BoxId,
        node: NodeId,
        nodes: &[NodeId],
        styles: &NodeStyles,
        depth: usize,
    ) {
        let has_items = matches!(
            self.tree[id].display,
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
        );
        let collected = self.collect(node, nodes, Some(styles), &styles.own, has_items, depth);
        self.finish(id, collected);
    }

    /// Puts what was collected into a box, as text if there is nothing else.
    fn finish(&mut self, id: BoxId, mut collected: Collected) {
        if collected.boxes.is_empty() && !collected.has_items {
            let content = collected.run.finish();
            let children = collected.run_boxes;
            let content = if content.is_blank() && children.is_empty() {
                Content::Boxes
            } else {
                Content::Inline(Box::new(content))
            };
            self.replace_children(id, children, content);
        } else {
            self.flush(&mut collected);
            if collected.has_items {
                let tree = &self.tree;
                collected.boxes.sort_by_key(|id| tree[*id].style.order);
            }
            self.replace_children(id, collected.boxes, Content::Boxes);
        }
    }

    fn collect(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        styles: Option<&NodeStyles>,
        style: &Rc<BoxStyle>,
        has_items: bool,
        depth: usize,
    ) -> Collected {
        let mut collected = Collected {
            boxes: Vec::new(),
            run: InlineBuilder::new(),
            run_boxes: Vec::new(),
            has_items,
            owner,
            style: style.clone(),
        };
        if let Some(before) = styles.and_then(|styles| styles.before.as_ref()) {
            self.pseudo(owner, before, &mut collected);
        }
        self.children(owner, nodes, style, &mut collected, depth);
        if let Some(after) = styles.and_then(|styles| styles.after.as_ref()) {
            self.pseudo(owner, after, &mut collected);
        }
        collected
    }

    /// Collects the children of an element that is itself part of the text, or that has no box.
    fn children(
        &mut self,
        parent: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        collected: &mut Collected,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            self.document
                .report(Unsupported::Element("elements in too many others".into()));
            return;
        }
        for node in nodes {
            let Some(content) = self.document.document().get(*node) else {
                continue;
            };
            match &content.kind {
                NodeKind::Text(text) => collected.run.text(parent, style, text),
                NodeKind::Element(element) => {
                    let tag = element.tag.clone();
                    self.child_element(*node, &tag, style, collected, depth);
                }
            }
        }
    }

    fn child_element(
        &mut self,
        node: NodeId,
        tag: &str,
        parent_style: &Rc<BoxStyle>,
        collected: &mut Collected,
        depth: usize,
    ) {
        let Some(styles) = self.document.style(node) else {
            return;
        };
        let style = &styles.own;
        match (tag, style.display) {
            (_, Display::None) => {}
            ("br", _) => collected.run.line_break(node, parent_style),
            ("wbr", _) => collected.run.break_opportunity(),
            (_, Display::Contents) => {
                let nodes = self.document.document().children(node).to_vec();
                self.children(node, &nodes, style, collected, depth + 1);
            }
            _ if style.is_out_of_flow() => {
                let display = style.display.blockified();
                let Some(id) = self.element_box(node, &styles, display, depth + 1) else {
                    return;
                };
                self.place_out_of_flow(id, collected);
            }
            _ if collected.has_items || !style.display.is_inline_level() => {
                let display = style.display.blockified();
                self.flush(collected);
                let id = self.element_box(node, &styles, display, depth + 1);
                collected.boxes.extend(id);
            }
            (_, Display::Inline) if !self.is_replaced(node) => {
                collected.run.open(node, style);
                if let Some(before) = &styles.before {
                    self.pseudo(node, before, collected);
                }
                let nodes = self.document.document().children(node).to_vec();
                self.children(node, &nodes, style, collected, depth + 1);
                if let Some(after) = &styles.after {
                    self.pseudo(node, after, collected);
                }
                collected.run.close();
            }
            (_, display) => {
                let Some(id) = self.element_box(node, &styles, display, depth + 1) else {
                    return;
                };
                collected.run.atom(node, style, id);
                collected.run_boxes.push(id);
            }
        }
    }

    fn is_replaced(&self, node: NodeId) -> bool {
        self.element(node).is_some_and(|element| {
            element.namespace != Namespace::Html
                || ControlKind::of(element).is_some()
                || matches!(
                    &*element.tag,
                    "img"
                        | "canvas"
                        | "video"
                        | "audio"
                        | "iframe"
                        | "object"
                        | "embed"
                        | "webview"
                )
        })
    }

    fn place_out_of_flow(&mut self, id: BoxId, collected: &mut Collected) {
        if collected.has_items || collected.run.is_blank() {
            self.flush(collected);
            collected.boxes.push(id);
        } else {
            collected.run.out_of_flow(id);
            collected.run_boxes.push(id);
        }
    }

    /// Makes a box around the text so far, because something follows that is not text.
    fn flush(&mut self, collected: &mut Collected) {
        let content = collected.run.split();
        let children = std::mem::take(&mut collected.run_boxes);
        if content.is_blank() && children.is_empty() {
            return;
        }
        let style = Rc::new(collected.style.anonymous(Display::Block));
        let source = Source::Anonymous(collected.owner);
        let id = self.new_box(source, style, Display::Block);
        self.replace_children(id, children, Content::Inline(Box::new(content)));
        collected.boxes.push(id);
    }

    fn pseudo(&mut self, node: NodeId, style: &Rc<BoxStyle>, collected: &mut Collected) {
        let Some(CssContent::Items(items)) = &style.content else {
            return;
        };
        let attribute = |name: &str| {
            let element = self.document.document().element(node)?;
            element.attribute(name).map(str::to_owned)
        };
        let text: String = items
            .iter()
            .map(|item| match item {
                ContentItem::Text(text) => text.to_string(),
                ContentItem::Attribute(name) => attribute(name).unwrap_or_default(),
            })
            .collect();
        let is_item = collected.has_items || style.is_out_of_flow();
        match style.display {
            Display::None => {}
            Display::Inline | Display::Contents if !is_item => {
                collected.run.open(node, style);
                collected.run.text(node, style, &text);
                collected.run.close();
            }
            display => {
                let is_block = is_item || !display.is_inline_level();
                let display = if is_block {
                    display.blockified()
                } else {
                    display
                };
                let id = self.new_box(Source::Pseudo(node), style.clone(), display);
                let mut run = InlineBuilder::new();
                run.text(node, style, &text);
                let run = run.finish();
                if !run.is_blank() {
                    self.tree.get_mut(id).content = Content::Inline(Box::new(run));
                }
                if style.is_out_of_flow() {
                    self.place_out_of_flow(id, collected);
                } else if is_block {
                    self.flush(collected);
                    collected.boxes.push(id);
                } else {
                    collected.run.atom(node, style, id);
                    collected.run_boxes.push(id);
                }
            }
        }
    }

    /// Splits the children of a part of a table into those that belong there and runs of others,
    /// which need boxes around them. White space between the parts is nothing.
    fn parts(&mut self, nodes: &[NodeId], belongs: fn(Display) -> bool) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        for node in nodes {
            let Some(content) = self.document.document().get(*node) else {
                continue;
            };
            let styles = match &content.kind {
                NodeKind::Text(text) if text.trim().is_empty() => continue,
                NodeKind::Text(_) => None,
                NodeKind::Element(_) => self.document.style(*node),
            };
            let display = styles.as_ref().map(|styles| styles.own.display);
            match (styles, display) {
                (_, Some(Display::None)) => {}
                (_, Some(Display::Contents)) => {
                    let inner = self.document.document().children(*node).to_vec();
                    parts.extend(self.parts(&inner, belongs));
                }
                (Some(styles), Some(display)) if belongs(display) => {
                    parts.push(Part::Own(*node, styles, display));
                }
                _ => match parts.last_mut() {
                    Some(Part::Others(others)) => others.push(*node),
                    _ => parts.push(Part::Others(vec![*node])),
                },
            }
        }
        parts
    }

    fn table_parts(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
    ) -> Vec<BoxId> {
        let belongs = |display: Display| {
            display.is_row_group()
                || matches!(
                    display,
                    Display::Row | Display::Caption | Display::Column | Display::ColumnGroup
                )
        };
        self.assemble(owner, nodes, style, depth, belongs, Self::anonymous_row)
    }

    fn rows(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
    ) -> Vec<BoxId> {
        let belongs = |display| display == Display::Row;
        self.assemble(owner, nodes, style, depth, belongs, Self::anonymous_row)
    }

    fn cells(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
    ) -> Vec<BoxId> {
        let belongs = |display| display == Display::Cell;
        self.assemble(owner, nodes, style, depth, belongs, Self::anonymous_cell)
    }

    fn assemble(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
        belongs: fn(Display) -> bool,
        wrap: fn(&mut Self, NodeId, &[NodeId], &Rc<BoxStyle>, usize) -> BoxId,
    ) -> Vec<BoxId> {
        let mut boxes = Vec::new();
        for part in self.parts(nodes, belongs) {
            match part {
                Part::Own(node, styles, display) => {
                    boxes.extend(self.element_box(node, &styles, display, depth + 1));
                }
                Part::Others(nodes) => boxes.push(wrap(self, owner, &nodes, style, depth + 1)),
            }
        }
        boxes
    }

    fn anonymous_row(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
    ) -> BoxId {
        let own = Rc::new(style.anonymous(Display::Row));
        let id = self.new_box(Source::Anonymous(owner), own, Display::Row);
        let cells = self.cells(owner, nodes, style, depth);
        self.replace_children(id, cells, Content::Boxes);
        id
    }

    fn anonymous_cell(
        &mut self,
        owner: NodeId,
        nodes: &[NodeId],
        style: &Rc<BoxStyle>,
        depth: usize,
    ) -> BoxId {
        let own = Rc::new(style.anonymous(Display::Cell));
        let id = self.new_box(Source::Anonymous(owner), own, Display::Cell);
        let collected = self.collect(owner, nodes, None, style, false, depth);
        self.finish(id, collected);
        id
    }
}

enum Part {
    Own(NodeId, Rc<NodeStyles>, Display),
    Others(Vec<NodeId>),
}

/// The mark in front of a list item.
pub(crate) fn marker_text(marker: ListMarker, ordinal: i32) -> Option<String> {
    Some(match marker {
        ListMarker::None => return None,
        ListMarker::Disc => "\u{2022}".to_owned(),
        ListMarker::Circle => "\u{25e6}".to_owned(),
        ListMarker::Square => "\u{25aa}".to_owned(),
        ListMarker::Decimal => format!("{ordinal}."),
        ListMarker::Alphabetic { is_upper } => {
            let first = if is_upper { b'A' } else { b'a' };
            let mut letters = Vec::new();
            let mut rest = u32::try_from(ordinal).ok()?;
            while rest > 0 {
                rest -= 1;
                letters.push(char::from(first + (rest % 26) as u8));
                rest /= 26;
            }
            let letters: String = letters.into_iter().rev().collect();
            format!("{letters}.")
        }
        ListMarker::Roman { is_upper } => {
            const NUMERALS: &[(i32, &str)] = &[
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ];
            if !(1..4000).contains(&ordinal) {
                return Some(format!("{ordinal}."));
            }
            let mut rest = ordinal;
            let mut numeral = String::new();
            for (value, letters) in NUMERALS {
                while rest >= *value {
                    numeral.push_str(letters);
                    rest -= value;
                }
            }
            if is_upper {
                numeral.make_ascii_uppercase();
            }
            format!("{numeral}.")
        }
    })
}
