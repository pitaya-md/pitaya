//! Turns the boxes that are on screen into what GPUI paints, in the order in which CSS puts things
//! on top of each other.

use std::{collections::BTreeMap, rc::Rc};

use css::TransformFunction;
use gpui::{
    BorderStyle, BoxShadow, Corners, CursorStyle, Edges, Hsla, PaintQuad, Pixels, ShapedLine,
    SharedString, StrikethroughStyle, UnderlineStyle, WindowTextSystem, point, px, quad,
};
use plugin_host::dom::NodeId;
use rustc_hash::FxHashMap;
use taffy::{Point, Position};

use crate::{
    area::Area,
    boxes::{BoxId, BoxTree, Content, LayoutBox, Source, marker_text},
    control::ControlKind,
    inline::{FragmentKind, InlineContent},
    selection::SelectedRanges,
    style::{
        BoxStyle, Decoration, Decorations, Display, TextStyle, resolve_length,
        resolve_length_percentage,
    },
    text::{FontMetrics, TextCache, TextMeasurer, run},
};

const DRAGGED_OPACITY: f32 = 0.7;

#[derive(Clone)]
pub(crate) enum ItemKind {
    Quad(Box<PaintQuad>),
    Shadows {
        area: Area,
        radii: Corners<Pixels>,
        shadows: Vec<BoxShadow>,
    },
    Text {
        line: Box<ShapedLine>,
        x: f32,
        baseline: f32,
    },
    Svg {
        node: NodeId,
        area: Area,
        color: Hsla,
        /// Clockwise, in radians.
        turn: f32,
        scale: f32,
    },
    Image {
        node: NodeId,
        area: Area,
        radii: Corners<Pixels>,
        fit: crate::style::ObjectFit,
    },
    Control(usize),
}

pub(crate) struct Item {
    pub(crate) clip: Area,
    pub(crate) opacity: f32,
    pub(crate) kind: ItemKind,
}

/// Where a control of ours stands in for an element.
pub(crate) struct ControlPlace {
    pub(crate) node: NodeId,
    pub(crate) kind: ControlKind,
    pub(crate) area: Area,
    pub(crate) clip: Area,
    pub(crate) style: Rc<BoxStyle>,
}

/// Something that the user can point at. Later ones are on top.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub(crate) area: Area,
    pub(crate) node: NodeId,
    pub(crate) cursor: Option<CursorStyle>,
    pub(crate) text: Option<BoxId>,
}

/// A box that scrolls, where it is now.
#[derive(Clone, Debug)]
pub(crate) struct Scroller {
    pub(crate) id: BoxId,
    pub(crate) node: NodeId,
    pub(crate) area: Area,
    pub(crate) limit: Point<f32>,
    pub(crate) scrolls: Point<bool>,
}

#[derive(Default)]
pub(crate) struct DisplayList {
    pub(crate) items: Vec<Item>,
    pub(crate) targets: Vec<Target>,
    pub(crate) controls: Vec<ControlPlace>,
    pub(crate) scrollers: Vec<Scroller>,
}

#[derive(Clone, Copy)]
struct Frame {
    /// The corner that locations count from.
    x: f32,
    y: f32,
    clip: Area,
    opacity: f32,
    /// What shows of the nearest box that scrolls.
    view: Area,
    /// The box that something sticky stays in.
    container: Area,
    table: Option<Area>,
    turn: f32,
    scale: f32,
}

type Layers = BTreeMap<(i32, u32, usize), (BoxId, Frame)>;

impl DisplayList {
    /// What everything that takes the pointer covers.
    pub(crate) fn extent(&self) -> Area {
        let areas = self.targets.iter().map(|target| target.area);
        let visible = areas.filter(|area| area.width() > 0.0 && area.height() > 0.0);
        visible.reduce(Area::union).unwrap_or_default()
    }
}

pub(crate) struct Painter<'a> {
    pub(crate) tree: &'a BoxTree,
    pub(crate) scrolls: &'a FxHashMap<NodeId, Point<f32>>,
    pub(crate) selected: &'a SelectedRanges,
    pub(crate) selection_color: Hsla,
    pub(crate) system: &'a WindowTextSystem,
    pub(crate) text: &'a mut TextCache,
    pub(crate) list: DisplayList,
    /// The place of each box in the document, which orders those with the same `z-index`. Empty
    /// until something needs an order.
    pub(crate) order: Vec<u32>,
    pub(crate) sequence: usize,
}

impl Painter<'_> {
    /// Paints everything from the corner of the view.
    pub(crate) fn paint(mut self, view: Area, clip: Area) -> DisplayList {
        if let Some(root) = self.tree.root() {
            let frame = Frame {
                x: view.left,
                y: view.top,
                clip,
                opacity: 1.0,
                view,
                container: view,
                table: None,
                turn: 0.0,
                scale: 1.0,
            };
            self.context(root, frame);
        }
        self.list
    }

    /// Paints one box alone with its corner at this place, see-through and without our controls,
    /// which are only once in a window.
    pub(crate) fn paint_box(mut self, id: BoxId, corner: Point<f32>, clip: Area) -> Vec<Item> {
        let location = self.tree[id].layout.location;
        let frame = Frame {
            x: corner.x - location.x,
            y: corner.y - location.y,
            clip,
            opacity: DRAGGED_OPACITY,
            view: clip,
            container: clip,
            table: None,
            turn: 0.0,
            scale: 1.0,
        };
        self.context(id, frame);
        let is_painted = |item: &Item| !matches!(item.kind, ItemKind::Control(_));
        self.list.items.into_iter().filter(is_painted).collect()
    }

    /// Paints a box together with everything that is ordered within it.
    fn context(&mut self, id: BoxId, frame: Frame) {
        let mut layers = Layers::new();
        let Some(inner) = self.own(id, frame) else {
            return;
        };
        let (items, targets) = (self.list.items.len(), self.list.targets.len());
        self.content(id, inner, &mut layers);
        let (flow_items, flow_targets) = (self.list.items.len(), self.list.targets.len());
        while layers.first_key_value().is_some_and(|((z, ..), _)| *z < 0) {
            self.next_layer(&mut layers);
        }
        let behind = self.list.items.len() - flow_items;
        self.list.items[items..].rotate_right(behind);
        let behind = self.list.targets.len() - flow_targets;
        self.list.targets[targets..].rotate_right(behind);
        while !layers.is_empty() {
            self.next_layer(&mut layers);
        }
    }

    fn next_layer(&mut self, layers: &mut Layers) {
        let Some((_, (id, frame))) = layers.pop_first() else {
            return;
        };
        let style = &self.tree[id].style;
        if style.z_index.is_some() || style.opacity < 1.0 {
            self.context(id, frame);
        } else {
            self.flow(id, frame, layers);
        }
    }

    fn flow(&mut self, id: BoxId, frame: Frame, layers: &mut Layers) {
        if let Some(inner) = self.own(id, frame) {
            self.content(id, inner, layers);
        }
    }

    /// Paints the box itself and answers with the frame for its content, unless nothing of it is
    /// on screen.
    fn own(&mut self, id: BoxId, mut frame: Frame) -> Option<Frame> {
        let layout_box = &self.tree[id];
        let (layout, style) = (&layout_box.layout, &layout_box.style);
        let mut x = frame.x + layout.location.x;
        let mut y = frame.y + layout.location.y;
        let size = layout.size;
        if style.layout.position == Position::Sticky {
            let shift = sticky_shift(layout_box, Area::new(x, y, size.width, size.height), &frame);
            x += shift.x;
            y += shift.y;
        }
        for function in style.transform.iter().flat_map(|all| all.functions()) {
            match function {
                TransformFunction::Translate(across, down) => {
                    x += resolve_length(*across, size.width);
                    y += resolve_length(*down, size.height);
                }
                TransformFunction::Rotate(degrees) => frame.turn += degrees.to_radians(),
                TransformFunction::Scale(across, _) => frame.scale *= across,
            }
        }
        if !layout_box.ink.offset(x, y).touches(&frame.clip) {
            return None;
        }
        frame.opacity *= style.opacity;
        let area = Area::new(x, y, size.width, size.height);
        if style.is_visible {
            let is_ours = matches!(layout_box.content, Content::Control(kind) if kind.is_ours());
            if !is_ours {
                self.decorations(&style.decorations, area, &frame, [true, true]);
            }
            if style.takes_pointer {
                self.list.targets.push(Target {
                    area: area.intersect(frame.clip),
                    node: layout_box.node(),
                    cursor: style.cursor,
                    text: None,
                });
            }
            self.replaced(layout_box, area, &frame);
            self.marker(id, area, &frame);
        }
        let padding_box = area.inset(layout.border);
        let mut inner = Frame { x, y, ..frame };
        inner.container = padding_box.inset(layout.padding);
        if matches!(layout_box.display, Display::Table | Display::InlineTable) {
            inner.table = Some(area);
        }
        let scroll = style.scroll;
        if scroll.x.clips() {
            inner.clip.left = inner.clip.left.max(padding_box.left);
            inner.clip.right = inner.clip.right.min(padding_box.right);
        }
        if scroll.y.clips() {
            inner.clip.top = inner.clip.top.max(padding_box.top);
            inner.clip.bottom = inner.clip.bottom.min(padding_box.bottom);
        }
        if inner.clip.right <= inner.clip.left || inner.clip.bottom <= inner.clip.top {
            return None;
        }
        if scroll.x.is_container() || scroll.y.is_container() {
            let limit = Point {
                x: (layout_box.scroll_size.width - padding_box.width()).max(0.0),
                y: (layout_box.scroll_size.height - padding_box.height()).max(0.0),
            };
            let node = layout_box.node();
            if let Some(offset) = self.scrolls.get(&node) {
                inner.x -= offset.x.min(limit.x);
                inner.y -= offset.y.min(limit.y);
            }
            inner.view = padding_box;
            inner.container = inner
                .container
                .offset(inner.x - x, inner.y - y)
                .union(Area::new(
                    inner.x,
                    inner.y,
                    layout_box.scroll_size.width,
                    layout_box.scroll_size.height,
                ));
            self.list.scrollers.push(Scroller {
                id,
                node,
                area: padding_box.intersect(frame.clip),
                limit,
                scrolls: Point {
                    x: scroll.x.can_scroll() && limit.x > 0.5,
                    y: scroll.y.can_scroll() && limit.y > 0.5,
                },
            });
        }
        Some(inner)
    }

    fn content(&mut self, id: BoxId, inner: Frame, layers: &mut Layers) {
        let tree = self.tree;
        let layout_box = &tree[id];
        let mut children = inner;
        children.y += layout_box.content_offset;
        if let Content::Inline(content) = &layout_box.content {
            self.lines(id, content, &inner);
        }
        for child in &layout_box.children {
            let style = &tree[*child].style;
            if style.is_out_of_flow() {
                continue;
            }
            if style.is_positioned() || style.opacity < 1.0 || style.z_index.is_some() {
                let key = self.layer_key(*child);
                layers.insert(key, (*child, children));
            } else {
                self.flow(*child, children, layers);
            }
        }
        for child in &layout_box.hoisted {
            let key = self.layer_key(*child);
            layers.insert(key, (*child, inner));
        }
    }

    fn layer_key(&mut self, id: BoxId) -> (i32, u32, usize) {
        if self.order.is_empty() {
            self.order = self.tree.order();
        }
        self.sequence += 1;
        let z_index = self.tree[id].style.z_index.unwrap_or(0);
        (z_index, self.order[id.index()], self.sequence)
    }

    fn push(&mut self, frame: &Frame, kind: ItemKind) {
        self.list.items.push(Item {
            clip: frame.clip,
            opacity: frame.opacity,
            kind,
        });
    }

    /// `ends` tells whether the left and the right edge belong to this part of an element.
    fn decorations(
        &mut self,
        decorations: &Decorations,
        area: Area,
        frame: &Frame,
        ends: [bool; 2],
    ) {
        if !decorations.is_visible() || !area.touches(&frame.clip.grow(64.0)) {
            return;
        }
        let fade = |color: Hsla| color.opacity(frame.opacity);
        let radii = corners(decorations, area, ends);
        let bounds = area.bounds();
        if let Some(shadows) = &decorations.shadows {
            let shadows: Vec<_> = shadows
                .iter()
                .filter(|shadow| !shadow.inset)
                .map(|shadow| BoxShadow {
                    color: fade(ui::hsla(shadow.color)),
                    offset: point(px(shadow.offset_x), px(shadow.offset_y)),
                    blur_radius: px(shadow.blur),
                    spread_radius: px(shadow.spread),
                    inset: false,
                })
                .collect();
            if !shadows.is_empty() {
                let kind = ItemKind::Shadows {
                    area,
                    radii,
                    shadows,
                };
                let is_opaque = match decorations.gradient {
                    Some(gradient) => gradient.samples().iter().all(|color| color.alpha >= 1.0),
                    None => decorations.background.a >= 1.0,
                };
                if !is_opaque {
                    // GPUI fills the shadow, and CSS leaves it out under the box.
                    for clip in area.around() {
                        let clip = clip.intersect(frame.clip);
                        self.push(&Frame { clip, ..*frame }, kind.clone());
                    }
                } else {
                    self.push(frame, kind);
                }
            }
        }
        let mut borders = [
            decorations.borders.top,
            decorations.borders.right,
            decorations.borders.bottom,
            decorations.borders.left,
        ];
        if !ends[0] {
            borders[3].width = 0.0;
        }
        if !ends[1] {
            borders[1].width = 0.0;
        }
        let mut background = Some(match decorations.gradient {
            Some(gradient) => ui::gradient_fill(gradient).opacity(frame.opacity),
            None => fade(decorations.background).into(),
        });
        let mut colors: Vec<(Hsla, bool)> = Vec::new();
        for border in borders {
            let look = (border.color, border.is_dashed);
            if border.width > 0.0 && border.color.a > 0.0 && !colors.contains(&look) {
                colors.push(look);
            }
        }
        if colors.is_empty() {
            colors.push((gpui::transparent_black(), false));
        }
        for (color, is_dashed) in colors {
            let width = |index: usize| {
                let border = borders[index];
                let is_same = border.color == color && border.is_dashed == is_dashed;
                px(if is_same { border.width } else { 0.0 })
            };
            let quad = quad(
                bounds,
                radii,
                background
                    .take()
                    .unwrap_or(gpui::transparent_black().into()),
                Edges {
                    top: width(0),
                    right: width(1),
                    bottom: width(2),
                    left: width(3),
                },
                fade(color),
                if is_dashed {
                    BorderStyle::Dashed
                } else {
                    BorderStyle::Solid
                },
            );
            self.push(frame, ItemKind::Quad(Box::new(quad)));
        }
        let outline = decorations.outline;
        if outline.width > 0.0 && outline.color.a > 0.0 {
            let reach = decorations.outline_offset + outline.width;
            let quad = quad(
                area.grow(reach).bounds(),
                radii.map(|radius| {
                    if *radius > Pixels::ZERO {
                        *radius + px(reach)
                    } else {
                        *radius
                    }
                }),
                gpui::transparent_black(),
                Edges::all(px(outline.width)),
                fade(outline.color),
                BorderStyle::Solid,
            );
            self.push(frame, ItemKind::Quad(Box::new(quad)));
        }
    }

    fn replaced(&mut self, layout_box: &LayoutBox, area: Area, frame: &Frame) {
        let node = layout_box.node();
        let style = &layout_box.style;
        let layout = &layout_box.layout;
        let content = area.inset(layout.border).inset(layout.padding);
        let kind = match &layout_box.content {
            Content::Boxes | Content::Inline(_) | Content::Table => return,
            Content::Image => ItemKind::Image {
                node,
                area: content,
                radii: corners(&style.decorations, content, [true, true]),
                fit: style.object_fit,
            },
            Content::Svg => ItemKind::Svg {
                node,
                area: content,
                color: style.text.color,
                turn: frame.turn,
                scale: frame.scale,
            },
            Content::Control(kind) => {
                self.list.controls.push(ControlPlace {
                    node,
                    kind: *kind,
                    area: content,
                    clip: frame.clip,
                    style: style.clone(),
                });
                ItemKind::Control(self.list.controls.len() - 1)
            }
            Content::Unsupported(tag) => {
                let name = SharedString::from(format!("<{tag}>"));
                let line = self.shape(name, &style.text, None);
                let baseline = content.top + f32::from(line.ascent);
                ItemKind::Text {
                    line: Box::new(line),
                    x: content.left,
                    baseline,
                }
            }
        };
        self.push(frame, kind);
    }

    /// The mark in front of a list item.
    fn marker(&mut self, id: BoxId, area: Area, frame: &Frame) {
        let layout_box = &self.tree[id];
        if layout_box.display != Display::ListItem {
            return;
        }
        let style = &layout_box.style;
        let Some(text) = marker_text(style.list_marker, layout_box.ordinal) else {
            return;
        };
        let baseline = first_baseline(self.tree, id).unwrap_or_else(|| {
            let metrics = self.metrics(&style.text);
            layout_box.layout.border.top + layout_box.layout.padding.top + metrics.ascent
        });
        let line = self.shape(text.into(), &style.text, None);
        let x = area.left - f32::from(line.width) - style.text.font_size * 0.5;
        let kind = ItemKind::Text {
            line: Box::new(line),
            x,
            baseline: area.top + baseline,
        };
        self.push(frame, kind);
    }

    fn metrics(&mut self, style: &TextStyle) -> FontMetrics {
        TextMeasurer::new(self.text, self.system).metrics(style)
    }

    fn shape(&self, text: SharedString, style: &TextStyle, opacity: Option<f32>) -> ShapedLine {
        let mut run = run(style, text.len());
        let opacity = opacity.unwrap_or(1.0);
        run.color = run.color.opacity(opacity);
        let color = style.decoration_color.opacity(opacity);
        let thickness = px((style.font_size / 14.0).max(1.0));
        match style.decoration {
            Decoration::None => {}
            Decoration::Underline => {
                run.underline = Some(UnderlineStyle {
                    thickness,
                    color: Some(color),
                    wavy: style.is_wavy,
                });
            }
            Decoration::LineThrough => {
                run.strikethrough = Some(StrikethroughStyle {
                    thickness,
                    color: Some(color),
                });
            }
        }
        self.system
            .shape_line(text, px(style.font_size), &[run], None)
    }

    fn lines(&mut self, id: BoxId, content: &InlineContent, frame: &Frame) {
        let layout_box = &self.tree[id];
        let layout = &layout_box.layout;
        let x = frame.x + layout.border.left + layout.padding.left;
        let y = frame.y + layout.border.top + layout.padding.top + layout_box.content_offset;
        let first = content
            .lines
            .partition_point(|line| y + line.top + line.height < frame.clip.top);
        let selected = self.selected.get(&id);
        for line in &content.lines[first..] {
            if y + line.top > frame.clip.bottom {
                break;
            }
            for part in &line.parts {
                let element = &content.elements[part.element];
                if !element.style.is_visible {
                    continue;
                }
                let area = Area::new(x + part.x, y + part.y, part.width, part.height);
                let ends = [part.has_start, part.has_end];
                self.decorations(&element.style.decorations, area, frame, ends);
                self.target(area, element.node, &element.style, None, frame);
            }
            let row = Area::new(0.0, y + line.top, 0.0, line.height);
            for fragment in &line.fragments {
                let piece = &content.pieces[fragment.piece];
                if !piece.style.is_visible {
                    continue;
                }
                let text: SharedString = match &fragment.kind {
                    FragmentKind::Text(range) => content.text[range.clone()].to_owned().into(),
                    FragmentKind::Ellipsis => "\u{2026}".into(),
                    FragmentKind::Atom(_) => continue,
                };
                let area = Area {
                    left: x + fragment.x,
                    right: x + fragment.x + fragment.width,
                    ..row
                };
                let is_blank =
                    text.trim().is_empty() && piece.style.text.decoration == Decoration::None;
                let shaped = self.shape(text, &piece.style.text, Some(frame.opacity));
                if let (Some(selected), FragmentKind::Text(range)) = (selected, &fragment.kind) {
                    self.selection(selected, range, &shaped, area, frame);
                }
                if !is_blank {
                    let kind = ItemKind::Text {
                        line: Box::new(shaped),
                        x: x + fragment.x,
                        baseline: y + fragment.y,
                    };
                    self.push(frame, kind);
                }
                self.target(area, piece.node, &piece.style, Some(id), frame);
            }
        }
        if layout_box.style.selects_text && layout_box.style.takes_pointer {
            // Pointing beside a line selects from its end.
            if let Some(last) = self
                .list
                .targets
                .iter_mut()
                .rev()
                .find(|target| target.node == layout_box.node() && target.text.is_none())
            {
                last.text = Some(id);
            }
        }
    }

    fn selection(
        &mut self,
        selected: &std::ops::Range<usize>,
        range: &std::ops::Range<usize>,
        line: &ShapedLine,
        area: Area,
        frame: &Frame,
    ) {
        let start = selected.start.max(range.start);
        let end = selected.end.min(range.end);
        if start >= end {
            return;
        }
        let x = |offset: usize| area.left + f32::from(line.x_for_index(offset - range.start));
        let highlight = Area {
            left: x(start),
            right: x(end),
            ..area
        };
        let color = self.selection_color;
        self.push(
            frame,
            ItemKind::Quad(Box::new(gpui::fill(highlight.bounds(), color))),
        );
    }

    fn target(
        &mut self,
        area: Area,
        node: NodeId,
        style: &BoxStyle,
        text: Option<BoxId>,
        frame: &Frame,
    ) {
        if !style.takes_pointer {
            return;
        }
        self.list.targets.push(Target {
            area: area.intersect(frame.clip),
            node,
            cursor: style.cursor,
            text: text.filter(|_| style.selects_text),
        });
    }
}

fn corners(decorations: &Decorations, area: Area, ends: [bool; 2]) -> Corners<Pixels> {
    let smaller = area.width().min(area.height());
    let radius = |index: usize, is_there: bool| {
        if !is_there {
            return Pixels::ZERO;
        }
        px(resolve_length(decorations.radii[index], smaller).clamp(0.0, (smaller / 2.0).max(0.0)))
    };
    Corners {
        top_left: radius(0, ends[0]),
        top_right: radius(1, ends[1]),
        bottom_right: radius(2, ends[1]),
        bottom_left: radius(3, ends[0]),
    }
}

/// How far a sticky box moves to stay in view, without leaving the box that it is in.
fn sticky_shift(layout_box: &LayoutBox, area: Area, frame: &Frame) -> Point<f32> {
    let is_table_part = layout_box.display.is_row_group()
        || matches!(layout_box.display, Display::Row | Display::Cell);
    let container = frame
        .table
        .filter(|_| is_table_part)
        .unwrap_or(frame.container);
    let inset = &layout_box.style.layout.inset;
    let view = frame.view;
    let axis = |start: taffy::LengthPercentageAuto,
                end: taffy::LengthPercentageAuto,
                own: (f32, f32),
                view: (f32, f32),
                limit: (f32, f32)| {
        let size = view.1 - view.0;
        let mut shift = 0.0_f32;
        if !end.is_auto() {
            let edge = view.1 - resolve_length_percentage(end, size);
            shift = (edge - own.1).min(0.0).max((limit.0 - own.0).min(0.0));
        }
        if !start.is_auto() {
            let edge = view.0 + resolve_length_percentage(start, size);
            if own.0 + shift < edge {
                shift = (edge - own.0).min((limit.1 - own.1).max(0.0));
            }
        }
        shift
    };
    Point {
        x: axis(
            inset.left,
            inset.right,
            (area.left, area.right),
            (view.left, view.right),
            (container.left, container.right),
        ),
        y: axis(
            inset.top,
            inset.bottom,
            (area.top, area.bottom),
            (view.top, view.bottom),
            (container.top, container.bottom),
        ),
    }
}

/// The baseline of the first line in a box, from its top.
fn first_baseline(tree: &BoxTree, id: BoxId) -> Option<f32> {
    let layout_box = &tree[id];
    if let Content::Inline(content) = &layout_box.content {
        let layout = &layout_box.layout;
        let top = layout.border.top + layout.padding.top + layout_box.content_offset;
        return content.lines.first().map(|line| top + line.baseline);
    }
    layout_box.children.iter().find_map(|child| {
        let child_box = &tree[*child];
        let is_ours = !child_box.style.is_out_of_flow()
            && child_box.source != Source::Pseudo(layout_box.node());
        is_ours
            .then(|| first_baseline(tree, *child))
            .flatten()
            .map(|baseline| child_box.layout.location.y + baseline)
    })
}
