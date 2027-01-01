use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Corners, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, ScaledPixels, SharedString, Styled,
    TextAlign, TextRun, TransformationMatrix, Window, canvas, div, fill, point, px, quad, radians,
    size,
};
use graph::{NodeKind, Place};
use tags_ui::VaultTags;
use ui::{Camera, ThemeContext, hsla};
use workspace::{HoveredNote, NoteSpot};

use super::{GraphTab, label, pointer::Gesture};
use crate::answer::Shown;

const LEAST_RADIUS: f32 = 4.;
const MOST_RADIUS: f32 = 30.;
/// How much is left of what has no link to the node under the pointer.
const FADED: f32 = 0.25;
/// How many lines a frame draws. With more of them the view is only full of color, and closer to the
/// notes fewer are in it.
const MOST_LINES: usize = 20_000;
/// From how many lines they fade, so that the notes stay easy to see.
const CROWD: f32 = 2_000.;
const LEAST_OPACITY: f32 = 0.35;
/// From which size of the graph names show, and from which they show whole.
const NAMES_FROM: f64 = 0.35;
const NAMES_WHOLE: f64 = 0.7;
const MOST_LETTERS: usize = 40;
const UNDER_NODE: Pixels = px(3.);

/// The size of the pictures that are stretched, in pixels of the screen.
const LINE_WIDTH: f32 = 16.;
const LINE_HEIGHT: f32 = 4.;
/// Half of the thinnest line that has no gaps, as its edges fade over as much.
const LEAST_HALF: f32 = 0.7;
/// How much of its picture a dot fills.
const DOT_PART: f32 = 0.875;
/// The smallest picture of a dot, and the largest.
const DOTS: [f32; 2] = [4., 256.];
const LINE: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 4"><path d="M0 1h16v2H0z"/></svg>"#;
/// Its tip is as far from the middle as its back.
const ARROW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M15 8L1 15V1z"/></svg>"#;
const ARROW_PICTURE: f32 = 16.;
const ARROW_PART: f32 = 0.875;
/// From which size of the graph arrows show, and from which they show whole.
const ARROWS_FROM: f64 = 0.15;
const ARROWS_WHOLE: f64 = 0.3;
const DOT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7"/></svg>"#;

/// How large a node is on the screen. From far away it gets smaller less quickly than the graph.
pub(super) fn radius(references: u32, size: f64, zoom: f64) -> f32 {
    let radius = 2. + 2. * (references as f32 + 1.).sqrt();
    radius.clamp(LEAST_RADIUS, MOST_RADIUS) * (size * zoom.sqrt()) as f32
}

struct Colors {
    background: Hsla,
    line: Hsla,
    note: Hsla,
    missing: Hsla,
    tag: Hsla,
    attachment: Hsla,
    focused: Hsla,
    text: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Self {
        let colors = &cx.theme().colors;
        Self {
            background: colors.background,
            line: colors.graph_line,
            note: colors.graph_node,
            missing: colors.graph_node_unresolved,
            tag: colors.graph_node_tag,
            attachment: colors.graph_node_attachment,
            focused: colors.graph_node_focused,
            text: colors.graph_text,
        }
    }
}

/// Everything that a frame needs, so that the painting does not read the tab.
struct Picture {
    shown: Arc<Shown>,
    places: Arc<[Place]>,
    camera: Camera,
    lit: Option<(usize, Arc<[bool]>)>,
    chosen: Option<usize>,
    groups: Arc<[Option<u32>]>,
    /// The color of each group, unless it is not there any more.
    group_colors: Vec<Option<Hsla>>,
    arrows: bool,
    text_fade: f64,
    node_size: f64,
    link_thickness: f64,
    tags: gpui::Entity<VaultTags>,
}

impl GraphTab {
    pub(super) fn canvas(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picture = self.picture();
        let (view, tab) = (cx.entity(), cx.entity());
        let painting = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                view.update(cx, |this, cx| this.set_view(bounds, cx));
                if let Some(picture) = &picture {
                    picture.paint(bounds, window, cx);
                }
                let moved = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        let is_over = hitbox.is_hovered(window);
                        moved.update(cx, |this, cx| this.on_move(event, is_over, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        let in_new_tab = event.modifiers.secondary(cx);
                        view.update(cx, |this, cx| this.on_release(in_new_tab, window, cx));
                    }
                });
            },
        );
        let area = div()
            .id("graph-canvas")
            .debug_selector(|| "graph-canvas".into())
            .size_full()
            .cursor(match (&self.gesture, self.hovered) {
                (Some(Gesture::Canvas { .. }), _) => CursorStyle::ClosedHand,
                (_, Some(_)) => CursorStyle::PointingHand,
                _ => CursorStyle::Arrow,
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_menu))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .child(painting.size_full());
        NoteSpot::several(area, move |position, cx| {
            let (path, bounds) = tab.read(cx).file_at(position)?;
            Some((HoveredNote::File { path, place: 0 }, bounds))
        })
    }

    fn set_view(&mut self, view: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        // The size is known while the window draws, when a change does not make it draw again.
        let tab = cx.weak_entity();
        cx.defer(move |cx| {
            tab.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    fn picture(&mut self) -> Option<Picture> {
        let shown = self.shown.clone()?;
        let dragged = self.held().map(|(node, _)| node);
        let lit = dragged.or(self.hovered);
        if self.lit.as_ref().map(|(node, _)| *node) != lit {
            self.lit = lit.map(|node| (node, neighbors(&shown, node)));
        }
        let group_colors = self.searches.iter().map(|search| {
            let mut groups = self.options.groups.iter();
            let group = groups.find(|group| group.search == *search)?;
            Some(hsla(group.color))
        });
        Some(Picture {
            shown,
            places: self.places.clone(),
            camera: self.shown_part(),
            lit: self.lit.clone(),
            chosen: self.chosen,
            groups: self.groups.clone(),
            group_colors: group_colors.collect(),
            arrows: self.options.arrows,
            text_fade: self.options.text_fade,
            node_size: self.options.node_size,
            link_thickness: self.options.link_thickness,
            tags: self.tags.clone(),
        })
    }
}

/// Which nodes a link joins with this one, and the node itself.
fn neighbors(shown: &Shown, node: usize) -> Arc<[bool]> {
    let mut lit = vec![false; shown.graph.nodes().len()];
    lit[node] = true;
    for link in shown.graph.links() {
        let (from, to) = (link.from as usize, link.to as usize);
        if from == node || to == node {
            lit[from] = true;
            lit[to] = true;
        }
    }
    lit.into()
}

impl Picture {
    fn paint(&self, view: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let colors = Colors::new(cx);
        let (camera, zoom) = (self.camera, self.camera.zoom);
        let middles = self.places.iter();
        let middles =
            middles.map(|place| view.origin + camera.shown((place.x.into(), place.y.into())));
        let middles: Vec<Point<Pixels>> = middles.collect();
        let width = (zoom.sqrt() as f32).clamp(0.6, 2.) * self.link_thickness as f32;
        let arrows = match self.arrows {
            true => shown_part(zoom, ARROWS_FROM, ARROWS_WHOLE),
            false => 0.,
        };
        let links = self.shown.graph.links();
        let is_lit = |node: usize| self.lit.as_ref().is_none_or(|(_, lit)| lit[node]);
        let center = self.lit.as_ref().map(|(node, _)| *node);

        // A layer has one place in the order of what is drawn, and the nodes come in the next one.
        // The first rectangle makes this layer as large as the view, so that every other is above.
        window.paint_layer(|window| {
            window.paint_quad(fill(view, colors.background));
            let lines = links
                .iter()
                .map(|link| (link.from as usize, link.to as usize));
            let lines = lines.filter(|(from, to)| {
                center.is_none_or(|center| *from != center && *to != center)
                    && may_cross(middles[*from], middles[*to], view)
            });
            let lines: Vec<_> = lines.collect();
            let count = lines.len();
            let crowd = (CROWD / count as f32).sqrt().clamp(LEAST_OPACITY, 1.);
            let color = match center {
                Some(_) => colors.line.opacity(crowd * FADED),
                None => colors.line.opacity(crowd),
            };
            let part = MOST_LINES as f32 / count as f32;
            for (from, to) in lines {
                if part >= 1. || rank(from, to) < part {
                    paint_line(middles[from], middles[to], width, color, view, window, cx);
                    let color = color.opacity(arrows);
                    self.paint_arrow(
                        middles[from],
                        middles[to],
                        to,
                        width,
                        color,
                        view,
                        window,
                        cx,
                    );
                }
            }
        });
        if let Some(center) = center {
            window.paint_layer(|window| {
                let links = links
                    .iter()
                    .filter(|link| link.from as usize == center || link.to as usize == center);
                for link in links {
                    let (from, to) = (middles[link.from as usize], middles[link.to as usize]);
                    paint_line(from, to, width, colors.focused, view, window, cx);
                    let (end, color) = (link.to as usize, colors.focused.opacity(arrows));
                    self.paint_arrow(from, to, end, width, color, view, window, cx);
                }
            });
        }

        let nodes = self.shown.graph.nodes().iter().zip(&self.shown.references);
        let nodes = nodes.zip(&middles).enumerate();
        let in_view: Vec<_> = nodes
            .filter_map(|(index, ((node, references), middle))| {
                let radius = radius(*references, self.node_size, zoom);
                let around = view.dilate(px(radius + 40.));
                around
                    .contains(middle)
                    .then_some((index, node, *middle, radius))
            })
            .collect();
        if let Some((_, _, middle, radius)) = in_view
            .iter()
            .find(|(index, ..)| Some(*index) == self.chosen)
        {
            let radius = px(radius + 4.);
            let ring = Bounds::centered_at(*middle, size(radius * 2., radius * 2.));
            window.paint_quad(quad(
                ring,
                Corners::all(radius),
                colors.background,
                px(2.),
                colors.focused,
                gpui::BorderStyle::Solid,
            ));
        }
        let tags = self.tags.clone();
        window.paint_layer(|window| {
            for (index, node, middle, radius) in &in_view {
                let color = match node.kind {
                    _ if center == Some(*index) || self.shown.center == Some(*index) => {
                        colors.focused
                    }
                    _ if let Some(color) = self.group_color(*index) => color,
                    NodeKind::Note => colors.note,
                    NodeKind::Missing => colors.missing,
                    NodeKind::Attachment => colors.attachment,
                    NodeKind::Tag => tags.read(cx).color(&node.name).unwrap_or(colors.tag),
                };
                let color = match is_lit(*index) {
                    true => color,
                    false => color.opacity(FADED),
                };
                paint_dot(*middle, *radius, color, window, cx);
            }
        });

        let names = shown_part(zoom / self.text_fade.exp2(), NAMES_FROM, NAMES_WHOLE);
        window.paint_layer(|window| {
            for (index, node, middle, radius) in &in_view {
                let opacity = match center {
                    Some(center) if center == *index => 1.,
                    Some(_) if !is_lit(*index) => names * FADED,
                    _ => names,
                };
                if opacity > 0. {
                    let below = *middle + point(px(0.), px(*radius) + UNDER_NODE);
                    paint_name(label(node), below, colors.text.opacity(opacity), window, cx);
                }
            }
        });
    }

    fn group_color(&self, node: usize) -> Option<Hsla> {
        let group = (*self.groups.get(node)?)?;
        *self.group_colors.get(group as usize)?
    }

    /// Ends at the side of the node that the link leads to.
    #[expect(
        clippy::too_many_arguments,
        reason = "only the painting of lines calls it"
    )]
    fn paint_arrow(
        &self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        node: usize,
        width: f32,
        color: Hsla,
        view: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        if color.a == 0. || !view.contains(&to) {
            return;
        }
        let zoom = self.camera.zoom;
        let radius = radius(self.shown.references[node], self.node_size, zoom);
        let length = 6. * zoom.sqrt() as f32 + 3. * width;
        let by = to - from;
        let distance = by.magnitude() as f32;
        if distance < radius + length {
            return;
        }
        let middle = to - by * ((radius + length / 2.) / distance);
        let scale = length * window.scale_factor() / (ARROW_PICTURE * ARROW_PART);
        let turned = TransformationMatrix::unit()
            .rotate(radians(f32::from(by.y).atan2(f32::from(by.x))))
            .scale(size(scale, scale));
        let picture = size(ARROW_PICTURE, ARROW_PICTURE);
        paint_picture(
            "graph-arrow",
            ARROW,
            picture,
            middle,
            turned,
            color,
            window,
            cx,
        );
    }
}

/// How much shows of what comes as the graph gets larger.
fn shown_part(zoom: f64, from: f64, whole: f64) -> f32 {
    ((zoom - from) / (whole - from)).clamp(0., 1.) as f32
}

fn paint_name(
    name: SharedString,
    top: Point<Pixels>,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let name = match name.char_indices().nth(MOST_LETTERS) {
        Some((end, _)) => format!("{}…", name[..end].trim_end()).into(),
        None => name,
    };
    // A line has no breaks.
    let name: SharedString = match name.contains(['\n', '\r']) {
        true => name.replace(['\n', '\r'], " ").into(),
        false => name,
    };
    let font_size = cx.theme().metrics.font_size;
    let run = TextRun {
        len: name.len(),
        font: window.text_style().font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(name, font_size, &[run], None);
    let origin = top - point(line.width / 2., px(0.));
    let painted = line.paint(origin, font_size * 1.3, TextAlign::Left, None, window, cx);
    if let Err(error) = painted {
        log::error!("the name of a node cannot be drawn: {error:#}");
    }
}

/// Whether a line has a part in the view, or near one of its corners.
fn may_cross(from: Point<Pixels>, to: Point<Pixels>, view: Bounds<Pixels>) -> bool {
    let (start, end) = (view.origin, view.bottom_right());
    !(from.x < start.x && to.x < start.x
        || from.y < start.y && to.y < start.y
        || from.x > end.x && to.x > end.x
        || from.y > end.y && to.y > end.y)
}

/// The part of a line in the view, as the middle of what is drawn has to be there.
fn clip(
    from: Point<Pixels>,
    to: Point<Pixels>,
    view: Bounds<Pixels>,
) -> Option<[Point<Pixels>; 2]> {
    let by = to - from;
    let (mut start, mut end) = (0f32, 1f32);
    let sides = [
        (-by.x, from.x - view.left()),
        (by.x, view.right() - from.x),
        (-by.y, from.y - view.top()),
        (by.y, view.bottom() - from.y),
    ];
    for (by, room) in sides.map(|(by, room)| (f32::from(by), f32::from(room))) {
        if by == 0. && room < 0. {
            return None;
        } else if by < 0. {
            start = start.max(room / by);
        } else if by > 0. {
            end = end.min(room / by);
        }
    }
    (start < end).then(|| [from + by * start, from + by * end])
}

/// Where a line comes when not all are drawn, from 0 to 1. It is always the same for a line, so that
/// the others only join it as the view gets closer.
fn rank(from: usize, to: usize) -> f32 {
    let mixed = (from as u32).wrapping_mul(0x9E37_79B1) ^ (to as u32).wrapping_mul(0x85EB_CA77);
    (mixed.wrapping_mul(0xC2B2_AE3D) >> 8) as f32 / (1 << 24) as f32
}

/// Turns and stretches one small picture, which the graphics card draws many times at once. A path
/// for each line takes several times as long.
fn paint_line(
    from: Point<Pixels>,
    to: Point<Pixels>,
    width: f32,
    color: Hsla,
    view: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let Some([from, to]) = clip(from, to, view) else {
        return;
    };
    let by = to - from;
    let length = by.magnitude() as f32;
    let scale = window.scale_factor();
    let half = (width * scale).max(1.) / 2.;
    let drawn = half.max(LEAST_HALF);
    let color = color.opacity(half / drawn);
    let turned = TransformationMatrix::unit()
        .rotate(radians(f32::from(by.y).atan2(f32::from(by.x))))
        .scale(size(length * scale / LINE_WIDTH, drawn));
    let middle = from + by / 2.;
    let picture = size(LINE_WIDTH, LINE_HEIGHT);
    paint_picture(
        "graph-line",
        LINE,
        picture,
        middle,
        turned,
        color,
        window,
        cx,
    );
}

fn paint_dot(middle: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window, cx: &App) {
    let width = radius * 2. * window.scale_factor() / DOT_PART;
    // Close to its size on the screen, a picture stays smooth.
    let picture = (width.max(1.).log2().ceil().exp2()).clamp(DOTS[0], DOTS[1]);
    let scaled = TransformationMatrix::unit().scale(size(width / picture, width / picture));
    let picture = size(picture, picture);
    paint_picture("graph-dot", DOT, picture, middle, scaled, color, window, cx);
}

/// Draws a picture of a size in pixels of the screen with its middle anywhere, also between pixels.
#[expect(clippy::too_many_arguments, reason = "only the two above call it")]
fn paint_picture(
    name: &'static str,
    svg: &[u8],
    picture: gpui::Size<f32>,
    middle: Point<Pixels>,
    change: TransformationMatrix,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let scale = window.scale_factor();
    let whole = middle.map(|length| (f32::from(length) * scale).round());
    let corner = point(whole.x - picture.width / 2., whole.y - picture.height / 2.);
    let bounds = Bounds {
        origin: corner.map(|length| px(length / scale)),
        size: picture.map(|length| px(length / scale)),
    };
    let back = whole.map(|length| ScaledPixels::from(-length));
    let change = TransformationMatrix::unit()
        .translate(middle.scale(scale))
        .compose(change)
        .translate(back);
    let painted = window.paint_svg(bounds, name.into(), Some(svg), change, color, cx);
    if let Err(error) = painted {
        log::error!("{name} cannot be drawn: {error:#}");
    }
}
