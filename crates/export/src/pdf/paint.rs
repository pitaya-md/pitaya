use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    rc::Rc,
};

use css::Color;
use krilla::{
    Document, SerializeSettings,
    action::{Action, LinkAction},
    annotation::{Annotation, LinkAnnotation, Target},
    destination::XyzDestination,
    geom::{PathBuilder, Point, Quadrilateral, Rect, Transform},
    metadata::Metadata,
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::{Fill, Stroke},
    surface::Surface,
    tagging::{
        Artifact, ArtifactType, ContentTag, Identifier, Node, SpanTag, Tag, TagGroup, TagTree,
    },
    text::{Font, GlyphId, KrillaGlyph},
};
use language::tr;
use parley::{Glyph, GlyphRun, PositionedLayoutItem};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use super::{
    PdfError,
    flow::{Child, Content, Entry, Flow, Line, NodeId, Nodes},
    look::{Look, MARGIN, PAGE_HEIGHT, PAGE_WIDTH, PIXEL},
    pagination::Sheet,
    text::{Goto, Ink, Mark},
};

/// How far the control points of a quarter circle are from its ends.
const ROUND: f32 = 0.5523;
/// The stroke that stands in for a bold font that the system does not have.
const EMBOLDEN: f32 = 1. / 30.;
/// Lines under and through words, from the baseline down, in parts of the size of the text. The
/// places that fonts give are not used, because a line would break where the font changes, as at an
/// emoji.
const UNDERLINE: f32 = 0.17;
const STRIKE: f32 = -0.33;
const STROKE: f32 = 0.068;

pub(crate) fn paint(title: &str, mut flow: Flow, sheets: &[Sheet]) -> Result<Vec<u8>, PdfError> {
    let mut places = HashMap::new();
    for (page, sheet) in sheets.iter().enumerate() {
        for placed in sheet.iter().filter(|placed| !placed.is_repeated) {
            places.insert(placed.piece, (page, MARGIN + placed.top));
        }
    }
    let destination = |piece: usize| {
        let (page, top) = places.get(&piece)?;
        Some(XyzDestination::new(*page, Point::from_xy(MARGIN, *top)))
    };
    let nodes = std::mem::take(&mut flow.nodes);
    let anchors = flow.anchors();
    let target = |goto: &Goto| match goto {
        Goto::Address(address) => {
            let action = LinkAction::new(utf8_percent_encode(address, UNSAFE).to_string());
            Some(Target::Action(Action::Link(action)))
        }
        Goto::Anchor(anchor) => {
            let piece = anchors.get(anchor)?;
            Some(Target::Destination(destination(*piece)?.into()))
        }
    };

    let mut document = Document::new_with(SerializeSettings {
        render_svg_glyph_fn: krilla_svg::render_svg_glyph,
        ..SerializeSettings::default()
    });
    let mut painter = Painter {
        nodes,
        fonts: HashMap::new(),
        link_nodes: HashMap::new(),
        look: Look::new(),
    };
    for sheet in sheets {
        let settings = PageSettings::from_wh(PAGE_WIDTH, PAGE_HEIGHT)
            .ok_or_else(|| PdfError::Document(tr!("the page has no size").to_string()))?;
        let mut page = document.start_page_with(settings);
        let mut surface = page.surface();
        for ground in &flow.grounds {
            let mut own = sheet
                .iter()
                .filter(|placed| !placed.is_repeated && ground.pieces.contains(&placed.piece));
            if let Some(first) = own.next() {
                let last = own.next_back().unwrap_or(first);
                let bottom = last.top + flow.pieces[last.piece].height;
                let top = MARGIN + first.top;
                let shape = Shape {
                    left: MARGIN + ground.left,
                    top,
                    right: MARGIN + ground.left + ground.width,
                    bottom: MARGIN + bottom,
                };
                decorate(&mut surface, |surface| {
                    shape.fill(ground.color, ground.radius, surface);
                });
            }
        }
        let mut links = BTreeMap::new();
        for placed in sheet {
            let piece = &flow.pieces[placed.piece];
            let top = MARGIN + placed.top;
            for content in &piece.content {
                let mut brush = Brush {
                    surface: &mut surface,
                    links: &mut links,
                    is_repeated: placed.is_repeated,
                };
                painter.content(content, top, piece.height, &mut brush)?;
            }
        }
        surface.finish();
        for (link, quads) in links {
            let (Some(target), Some(node)) =
                (target(&flow.links[link]), painter.link_nodes.get(&link))
            else {
                continue;
            };
            let link = LinkAnnotation::new_with_quad_points(quads, target);
            let id = page.add_tagged_annotation(Annotation::new_link(link, None));
            painter.nodes.0[node.0].children.push(Child::Content(id));
        }
        page.finish();
    }

    let mut entries = flow.outline.as_slice();
    let mut outline = Outline::new();
    while let Some(node) = outline_node(&mut entries, 0, &destination) {
        outline.push_child(node);
    }
    document.set_outline(outline);
    document.set_tag_tree(tag_tree(painter.nodes));
    let metadata = Metadata::new().title(title.to_owned());
    document.set_metadata(metadata.creator("Pitaya".to_owned()));
    let finished = document.finish();
    finished.map_err(|error| PdfError::Document(format!("{error:?}")))
}

/// The next heading that is deeper than `parent`, with all headings under it.
fn outline_node(
    entries: &mut &[Entry],
    parent: u8,
    destination: &impl Fn(usize) -> Option<XyzDestination>,
) -> Option<OutlineNode> {
    let (entry, rest) = entries.split_first()?;
    if entry.level <= parent {
        return None;
    }
    *entries = rest;
    let mut node = OutlineNode::new(entry.title.clone(), destination(entry.piece)?);
    while let Some(child) = outline_node(entries, entry.level, destination) {
        node.push_child(child);
    }
    Some(node)
}

fn tag_tree(nodes: Nodes) -> TagTree {
    let mut tree = TagTree::new();
    // A node comes after the one it is in, so from the end all children are ready.
    let mut ready: HashMap<usize, TagGroup> = HashMap::new();
    for (index, node) in nodes.0.into_iter().enumerate().rev() {
        let children = node.children.into_iter().filter_map(|child| match child {
            Child::Content(id) => Some(Node::from(id)),
            Child::Node(id) => ready.remove(&id.0).map(Node::from),
        });
        let children: Vec<Node> = children.collect();
        match node.tag {
            Some(tag) => {
                ready.insert(index, TagGroup::with_children(tag, children));
            }
            None => children.into_iter().for_each(|child| tree.push(child)),
        }
    }
    tree
}

/// All that an address in a PDF may not have as it is.
const UNSAFE: &AsciiSet = &CONTROLS.add(b' ');

type FontKey = (u64, u32, Vec<([u8; 4], u32)>);

struct Painter {
    nodes: Nodes,
    fonts: HashMap<FontKey, Font>,
    link_nodes: HashMap<usize, NodeId>,
    look: Look,
}

struct Brush<'a, 'b> {
    surface: &'a mut Surface<'b>,
    links: &'a mut BTreeMap<usize, Vec<Quadrilateral>>,
    /// Shown for the eye only, since the text was on an earlier page.
    is_repeated: bool,
}

#[derive(Clone, Copy)]
struct Shape {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

/// Adjacent runs that share something behind or through them.
struct Band<T> {
    key: T,
    shape: Shape,
}

/// Part of a line, in the order of the text.
struct Part {
    start: usize,
    link: Option<usize>,
    alt: Option<String>,
    id: Identifier,
}

impl Painter {
    fn content(
        &mut self,
        content: &Content,
        top: f32,
        height: f32,
        brush: &mut Brush<'_, '_>,
    ) -> Result<(), PdfError> {
        let semantic = &self.look.theme.tokens.semantic;
        match content {
            Content::Line(line) => self.line(line, top, brush)?,
            Content::Rule { left, width, color } => {
                let shape = Shape {
                    left: MARGIN + left,
                    top,
                    right: MARGIN + left + width,
                    bottom: top + height,
                };
                decorate(brush.surface, |surface| shape.fill(*color, 0., surface));
            }
            Content::Cells {
                edges,
                ground,
                has_top,
                has_bottom,
            } => {
                let border = semantic.border.default;
                let whole = Shape {
                    left: MARGIN + edges[0],
                    top,
                    right: MARGIN + edges[edges.len() - 1],
                    bottom: top + height,
                };
                let half = PIXEL / 2.;
                let across = |middle: f32| Shape {
                    left: whole.left - half,
                    top: middle - half,
                    right: whole.right + half,
                    bottom: middle + half,
                };
                decorate(brush.surface, |surface| {
                    if let Some(ground) = ground {
                        whole.fill(*ground, 0., surface);
                    }
                    for edge in edges.iter() {
                        let line = Shape {
                            left: MARGIN + edge - half,
                            right: MARGIN + edge + half,
                            ..whole
                        };
                        line.fill(border, 0., surface);
                    }
                    if *has_top {
                        across(whole.top).fill(border, 0., surface);
                    }
                    if *has_bottom {
                        across(whole.bottom).fill(border, 0., surface);
                    }
                });
            }
            Content::Check {
                left,
                baseline,
                size,
                is_done,
                node,
            } => {
                let (left, bottom) = (MARGIN + left, top + baseline + 0.1 * size);
                let shape = Shape {
                    left,
                    top: bottom - size,
                    right: left + size,
                    bottom,
                };
                let words = if *is_done { "☑" } else { "☐" };
                let tag = ContentTag::Span(SpanTag::empty().with_actual_text(Some(words)));
                let id = brush.surface.start_tagged(tag);
                if *is_done {
                    shape.fill(semantic.accent.default, 0.2 * size, brush.surface);
                    let mut tick = PathBuilder::new();
                    tick.move_to(left + 0.24 * size, bottom - 0.48 * size);
                    tick.line_to(left + 0.43 * size, bottom - 0.28 * size);
                    tick.line_to(left + 0.77 * size, bottom - 0.70 * size);
                    outline(tick, semantic.text.on_accent, 0.12 * size, brush.surface);
                } else {
                    let color = semantic.border.strong;
                    outline(shape.path(0.2 * size), color, PIXEL, brush.surface);
                }
                brush.surface.end_tagged();
                self.nodes.0[node.0].children.push(Child::Content(id));
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &Line, top: f32, brush: &mut Brush<'_, '_>) -> Result<(), PdfError> {
        let Some(set) = line.text.layout.get(line.index) else {
            return Ok(());
        };
        let metrics = set.metrics();
        let x = MARGIN + line.left;
        let y = top + line.top - metrics.block_min_coord;
        // Spaces at the end of the line are neither underlined nor part of a link.
        let start = x + metrics.inline_min_coord + metrics.offset;
        let ink = match line.text.layout.is_rtl() {
            true => start + metrics.hanging_advance..start + metrics.advance,
            false => start..start + metrics.advance - metrics.hanging_advance,
        };
        let items: Vec<_> = set.items().collect();
        let mut marks: Vec<Band<Rc<Mark>>> = Vec::new();
        let mut strokes: Vec<Band<Color>> = Vec::new();
        let mut links: Vec<Band<usize>> = Vec::new();
        for item in &items {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    let font = run.run().font_metrics();
                    let shape = |top: f32, bottom: f32| Shape {
                        left: (x + run.offset()).max(ink.start),
                        top: y + run.baseline() + top,
                        right: (x + run.offset() + run.advance()).min(ink.end),
                        bottom: y + run.baseline() + bottom,
                    };
                    let whole = shape(-font.ascent, font.descent);
                    let style = run.style();
                    if let Some(mark) = &style.brush.mark {
                        extend(&mut marks, mark.clone(), whole);
                    }
                    if let Some(link) = style.brush.link {
                        extend(&mut links, link, whole);
                    }
                    let offsets = [
                        (&style.underline, UNDERLINE),
                        (&style.strikethrough, STRIKE),
                    ];
                    let size = run.run().font_size();
                    for (stroke, offset) in offsets {
                        if let Some(stroke) = stroke {
                            let shape = shape(offset * size, (offset + STROKE) * size);
                            extend(&mut strokes, stroke.brush.color, shape);
                        }
                    }
                }
                PositionedLayoutItem::InlineBox(area) => {
                    if let Some(link) = line.text.pictures[area.id as usize].link {
                        let shape = Shape {
                            left: x + area.x,
                            top: y + area.y,
                            right: x + area.x + area.width,
                            bottom: y + area.y + area.height,
                        };
                        extend(&mut links, link, shape);
                    }
                }
            }
        }
        if !marks.is_empty() {
            decorate(brush.surface, |surface| {
                for Band { key: mark, shape } in marks {
                    let shape = Shape {
                        left: shape.left - mark.overhang,
                        right: shape.right + mark.overhang,
                        ..shape
                    };
                    let radius = mark.radius.min((shape.bottom - shape.top) / 2.);
                    if let Some(color) = mark.fill {
                        shape.fill(color, radius, surface);
                    }
                    if let Some(color) = mark.border {
                        outline(shape.path(radius), color, PIXEL, surface);
                    }
                }
            });
        }
        let mut parts = Vec::new();
        let mut waiting: (Option<usize>, std::vec::IntoIter<_>) = (None, Vec::new().into_iter());
        for item in &items {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    if waiting.0 != Some(run.run().index()) {
                        waiting = (Some(run.run().index()), glyphs(run).into_iter());
                    }
                    let own: Vec<_> = waiting.1.by_ref().take(run.glyphs().count()).collect();
                    self.run(run, own, line, (x, y), brush, &mut parts)?;
                }
                PositionedLayoutItem::InlineBox(area) => {
                    let picture = &line.text.pictures[area.id as usize];
                    let at = Transform::from_translate(x + area.x, y + area.y);
                    let id = brush.start(ContentTag::Other);
                    brush.surface.push_transform(&at);
                    picture
                        .drawing
                        .paint((area.width, area.height), brush.surface);
                    brush.surface.pop();
                    brush.surface.end_tagged();
                    if !brush.is_repeated {
                        for (link, [left, top, right, bottom]) in &picture.areas {
                            let shape = Shape {
                                left: x + area.x + left * area.width,
                                top: y + area.y + top * area.height,
                                right: x + area.x + right * area.width,
                                bottom: y + area.y + bottom * area.height,
                            };
                            if let Some(rect) = shape.rect() {
                                brush.links.entry(*link).or_default().push(rect.into());
                                let node = self.nodes.add(Tag::Link, line.node);
                                self.link_nodes.insert(*link, node);
                            }
                        }
                    }
                    parts.push(Part {
                        start: picture.index,
                        link: picture.link,
                        alt: Some(picture.alt.clone()),
                        id,
                    });
                }
            }
        }
        if !strokes.is_empty() {
            decorate(brush.surface, |surface| {
                for Band { key, shape } in strokes {
                    shape.fill(key, 0., surface);
                }
            });
        }
        if brush.is_repeated {
            return Ok(());
        }
        for Band { key, shape } in links {
            if let Some(rect) = shape.rect() {
                brush.links.entry(key).or_default().push(rect.into());
            }
        }
        parts.sort_by_key(|part| part.start);
        for part in parts {
            let mut node = line.node;
            if let Some(link) = part.link {
                let nodes = &mut self.nodes;
                let add = || nodes.add(Tag::Link, node);
                node = *self.link_nodes.entry(link).or_insert_with(add);
            }
            if let Some(alt) = part.alt {
                node = self.nodes.add(Tag::Figure(Some(alt)), node);
            }
            self.nodes.0[node.0].children.push(Child::Content(part.id));
        }
        Ok(())
    }

    fn run(
        &mut self,
        run: &GlyphRun<'_, Ink>,
        glyphs: Vec<(Glyph, Range<usize>)>,
        line: &Line,
        (x, y): (f32, f32),
        brush: &mut Brush<'_, '_>,
        parts: &mut Vec<Part>,
    ) -> Result<(), PdfError> {
        let Some(start) = glyphs.iter().map(|(_, range)| range.start).min() else {
            return Ok(());
        };
        let size = run.run().font_size();
        let glyphs: Vec<_> = glyphs
            .into_iter()
            .map(|(glyph, range)| {
                let (advance, x, y) = (glyph.advance / size, glyph.x / size, -glyph.y / size);
                KrillaGlyph::new(GlyphId::new(glyph.id), advance, x, y, 0., range, None)
            })
            .collect();
        let font = self.font(run)?;
        let ink = &run.style().brush;
        let synthesis = run.run().synthesis();
        let id = brush.start(ContentTag::Other);
        let surface = &mut *brush.surface;
        surface.set_fill(Some(fill(ink.color)));
        if synthesis.embolden() {
            surface.set_stroke(Some(stroke(ink.color, EMBOLDEN * size)));
        }
        let slant = synthesis.skew().unwrap_or_default().to_radians().tan();
        surface.push_transform(&Transform::from_row(
            1.,
            0.,
            -slant,
            1.,
            x + run.offset(),
            y + run.baseline(),
        ));
        let origin = Point::from_xy(0., 0.);
        surface.draw_glyphs(origin, &glyphs, font, &line.text.source, size, false);
        surface.pop();
        surface.set_stroke(None);
        surface.end_tagged();
        parts.push(Part {
            start,
            link: ink.link,
            alt: None,
            id,
        });
        Ok(())
    }

    fn font(&mut self, run: &GlyphRun<'_, Ink>) -> Result<Font, PdfError> {
        let font = run.run().font();
        let synthesis = run.run().synthesis();
        let variations = synthesis.variation_settings();
        let variations: Vec<_> = variations
            .map(|(tag, value)| (tag.to_bytes(), value))
            .collect();
        let bits = variations
            .iter()
            .map(|(tag, value)| (*tag, value.to_bits()));
        let key = (font.data.id(), font.index, bits.collect());
        if let Some(font) = self.fonts.get(&key) {
            return Ok(font.clone());
        }
        let (data, _) = font.data.clone().into_raw_parts();
        let coords = variations.iter();
        let coords: Vec<_> = coords
            .map(|(tag, value)| (krilla::text::Tag::new(tag), *value))
            .collect();
        let made = match coords.is_empty() {
            true => Font::new(data.into(), font.index),
            false => Font::new_variable(data.into(), font.index, &coords),
        };
        let made = made.ok_or(PdfError::Font)?;
        self.fonts.insert(key, made.clone());
        Ok(made)
    }
}

/// The glyphs of the run as they are drawn, each with the text it stands for.
fn glyphs(run: &GlyphRun<'_, Ink>) -> Vec<(Glyph, Range<usize>)> {
    let mut glyphs: Vec<(Glyph, Range<usize>)> = Vec::new();
    let mut before: Option<Range<usize>> = None;
    for cluster in run.run().visual_clusters() {
        let range = cluster.text_range();
        if cluster.is_ligature_continuation() {
            // Their text belongs to the glyphs of the ligature, which come before or after.
            match glyphs.last_mut() {
                Some((_, own)) if !cluster.is_rtl() => own.end = own.end.max(range.end),
                _ => {
                    let end = before.map_or(range.end, |before| before.end.max(range.end));
                    before = Some(range.start..end);
                }
            }
            continue;
        }
        let end = before
            .take()
            .map_or(range.end, |before| before.end.max(range.end));
        let own = range.start..end;
        glyphs.extend(cluster.glyphs().map(|glyph| (glyph, own.clone())));
    }
    glyphs
}

impl Brush<'_, '_> {
    fn start(&mut self, tag: ContentTag<'_>) -> Identifier {
        self.surface.start_tagged(match self.is_repeated {
            true => ContentTag::Artifact(Artifact::with_kind(ArtifactType::Other)),
            false => tag,
        })
    }
}

/// Draws what has no meaning for programs that read the page aloud.
fn decorate(surface: &mut Surface<'_>, draw: impl FnOnce(&mut Surface<'_>)) {
    let artifact = Artifact::with_kind(ArtifactType::Layout);
    surface.start_tagged(ContentTag::Artifact(artifact));
    draw(surface);
    surface.end_tagged();
}

fn extend<T: PartialEq>(bands: &mut Vec<Band<T>>, key: T, shape: Shape) {
    if shape.right <= shape.left {
        return;
    }
    match bands.last_mut() {
        Some(band) if band.key == key && (band.shape.right - shape.left).abs() < 0.5 => {
            band.shape.right = shape.right;
            band.shape.top = band.shape.top.min(shape.top);
            band.shape.bottom = band.shape.bottom.max(shape.bottom);
        }
        _ => bands.push(Band { key, shape }),
    }
}

fn rgb(color: Color) -> krilla::color::rgb::Color {
    let [red, green, blue, _] = color.to_rgba8();
    krilla::color::rgb::Color::new(red, green, blue)
}

fn opacity(color: Color) -> NormalizedF32 {
    NormalizedF32::new(color.alpha.clamp(0., 1.)).unwrap_or(NormalizedF32::ONE)
}

fn fill(color: Color) -> Fill {
    Fill {
        paint: rgb(color).into(),
        opacity: opacity(color),
        ..Fill::default()
    }
}

fn stroke(color: Color, width: f32) -> Stroke {
    Stroke {
        paint: rgb(color).into(),
        opacity: opacity(color),
        width,
        ..Stroke::default()
    }
}

fn outline(path: PathBuilder, color: Color, width: f32, surface: &mut Surface<'_>) {
    if let Some(path) = path.finish() {
        surface.set_fill(None);
        surface.set_stroke(Some(stroke(color, width)));
        surface.draw_path(&path);
        surface.set_stroke(None);
    }
}

impl Shape {
    fn rect(self) -> Option<Rect> {
        Rect::from_ltrb(self.left, self.top, self.right, self.bottom)
    }

    fn fill(self, color: Color, radius: f32, surface: &mut Surface<'_>) {
        if let Some(path) = self.path(radius).finish() {
            surface.set_fill(Some(fill(color)));
            surface.draw_path(&path);
        }
    }

    fn path(self, radius: f32) -> PathBuilder {
        let Self {
            left,
            top,
            right,
            bottom,
        } = self;
        let mut path = PathBuilder::new();
        if radius <= 0. {
            if let Some(rect) = self.rect() {
                path.push_rect(rect);
            }
            return path;
        }
        let near = radius * (1. - ROUND);
        path.move_to(left + radius, top);
        path.line_to(right - radius, top);
        path.cubic_to(right - near, top, right, top + near, right, top + radius);
        path.line_to(right, bottom - radius);
        path.cubic_to(
            right,
            bottom - near,
            right - near,
            bottom,
            right - radius,
            bottom,
        );
        path.line_to(left + radius, bottom);
        path.cubic_to(
            left + near,
            bottom,
            left,
            bottom - near,
            left,
            bottom - radius,
        );
        path.line_to(left, top + radius);
        path.cubic_to(left, top + near, left + near, top, left + radius, top);
        path.close();
        path
    }
}
