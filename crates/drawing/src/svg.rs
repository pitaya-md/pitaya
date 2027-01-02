use crate::{
    crop::{Shown, shown},
    outline::{Outline, Point, hatch, toward},
    pen::{Pen, exact},
    picture::part_of,
    scene::{
        Arrowhead, Content, Drawing, Element, FillStyle, Line, Shape, StrokeStyle, Text, TextAlign,
    },
    shapes::Shapes,
    sheet::around,
};
use html_escape::encode_double_quoted_attribute;
use language::tr;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    f64::consts::PI,
    fmt::Write,
};

const MARGIN: f64 = 16.;
pub(crate) const CANVAS: &str = "#ffffff";
/// The families of a new text, the best one first.
pub const USUAL_FONT: &str =
    "Excalifont, Virgil, Chalkboard SE, Segoe Print, Comic Sans MS, sans-serif";
const HATCH_ANGLE: f64 = -41. * PI / 180.;
/// How many lines may fill the shapes of one drawing. Beyond this, shapes get a solid color.
const HATCH_ROOM: usize = 100_000;
/// How many bytes of pictures one drawing may show. Many elements can show the same file, and each
/// of them takes its size again. Beyond this, a picture is a gray area.
const PICTURE_ROOM: usize = 100 * 1024 * 1024;
/// The same for the markup of SVG, which takes much more memory than pixels.
const SHAPE_ROOM: usize = 16 * 1024 * 1024;
const FRAME_COLOR: &str = "#bbbbbb";
const FRAME_NAME_COLOR: &str = "#999999";
pub(crate) const FRAME_NAME_SIZE: f64 = 14.;
pub(crate) const FRAME_NAME_FONT: &str = "sans-serif";
const FRAME_RADIUS: f64 = 8.;
/// How far the letters of the usual font reach above and below the line, in font sizes.
const ASCENT: f64 = 0.886;
const DESCENT: f64 = 0.374;

/// The picture of a drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    pub markup: String,
    pub width: f64,
    pub height: f64,
    pub links: Vec<Link>,
}

/// A part of a picture that leads somewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// As the drawing has it. It can lead anywhere.
    pub address: String,
    /// Left, top, right and bottom, in parts of the width and the height of the picture.
    pub area: [f32; 4],
}

impl Drawing {
    /// The whole drawing on its own background. `None` when there is nothing in it.
    pub fn to_svg(&self) -> Option<Svg> {
        Some(self.paint(self.bounds()?, true, Cropped::Whole, |_| true))
    }

    /// Like [`to_svg`](Self::to_svg), but without what is cropped away from a picture, because that
    /// can be there to hide it. Gives up when `goes_on` says no.
    pub fn to_svg_for_others(&self, goes_on: impl Fn() -> bool) -> Option<Svg> {
        let svg = self.paint(self.bounds()?, true, Cropped::OnlyWhatShows, |_| goes_on());
        goes_on().then_some(svg)
    }

    /// An area of the drawing with some of its elements, on its background or on nothing.
    pub(crate) fn paint(
        &self,
        area: [f64; 4],
        has_background: bool,
        cropped: Cropped,
        shows: impl Fn(&Element) -> bool,
    ) -> Svg {
        let [left, top, right, bottom] = area;
        let (width, height) = (right - left, bottom - top);
        let background = self.background.as_deref().unwrap_or(CANVAS);
        let mut painter = Painter {
            drawing: self,
            background,
            cropped,
            arrows: self.arrows(),
            hatch_room: HATCH_ROOM,
            picture_room: PICTURE_ROOM,
            shape_room: SHAPE_ROOM,
            names: 0,
            crops: 0,
            markup: String::new(),
        };
        // Writing to a string cannot fail, here and below.
        let _ = write!(
            painter.markup,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.2}" height="{height:.2}" viewBox="{left:.2} {top:.2} {width:.2} {height:.2}">"#,
        );
        if has_background {
            let _ = write!(
                painter.markup,
                r#"<rect x="{left:.2}" y="{top:.2}" width="{width:.2}" height="{height:.2}" fill="{background}"/>"#,
            );
        }
        let frames = painter.frames();
        for element in self.elements.iter().filter(|element| shows(element)) {
            let frame = element.frame_id.as_deref().and_then(|id| frames.get(id));
            painter.element(element, frame.copied());
        }
        painter.markup.push_str("</svg>");
        let links = self.elements.iter().filter(|element| shows(element));
        let links = links.filter_map(|element| {
            let address = element.link()?.to_owned();
            let [x, y, to_x, to_y] = around(element.turned_corners())?;
            let area = [
                (x - left) / width,
                (y - top) / height,
                (to_x - left) / width,
                (to_y - top) / height,
            ];
            let area = area.map(|side| side as f32);
            Some(Link { address, area })
        });
        let links = links.collect();
        Svg {
            markup: painter.markup,
            width,
            height,
            links,
        }
    }

    fn arrows(&self) -> HashSet<&str> {
        let arrows = self.elements.iter();
        arrows
            .filter(|element| matches!(element.shape, Shape::Arrow(_)))
            .map(|element| element.id.as_str())
            .collect()
    }

    /// The box around everything, also around what is turned.
    fn bounds(&self) -> Option<[f64; 4]> {
        let corners = self.elements.iter().flat_map(|element| {
            let above = match element.shape {
                Shape::Frame { .. } => FRAME_NAME_SIZE * 2.,
                _ => 0.,
            };
            let corners = element.turned_corners();
            corners
                .into_iter()
                .chain([(corners[0].0, corners[0].1 - above)])
        });
        let around = around(corners);
        around.map(|[left, top, right, bottom]| {
            [left - MARGIN, top - MARGIN, right + MARGIN, bottom + MARGIN]
        })
    }
}

pub(crate) fn frame_title(name: Option<&str>) -> &str {
    name.unwrap_or(tr!("Frame").as_str())
}

/// Above the frame and no wider. A longer name is cut off.
pub(crate) fn name_area(frame: &Element) -> [f64; 4] {
    let [left, top, right, _] = frame.bounds();
    [left, top - FRAME_NAME_SIZE * 1.6, right, top]
}

/// What the markup has of the file of a cropped picture.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cropped {
    Whole,
    OnlyWhatShows,
}

/// What the markup gets of a picture.
enum File<'a> {
    Pixels(Cow<'a, str>),
    Shapes(&'a Shapes),
}

struct Painter<'a> {
    drawing: &'a Drawing,
    background: &'a str,
    cropped: Cropped,
    arrows: HashSet<&'a str>,
    hatch_room: usize,
    picture_room: usize,
    shape_room: usize,
    names: usize,
    crops: usize,
    markup: String,
}

impl<'a> Painter<'a> {
    fn add(&mut self, markup: std::fmt::Arguments) {
        let _ = self.markup.write_fmt(markup);
    }

    /// Cuts off what reaches out of a frame. Frames are named by number, because an id could be
    /// anything.
    fn frames(&mut self) -> HashMap<&'a str, usize> {
        let mut frames = HashMap::new();
        for element in &self.drawing.elements {
            if !matches!(element.shape, Shape::Frame { .. }) {
                continue;
            }
            let number = frames.len();
            let (x, y, width, height) = (element.x, element.y, element.width, element.height);
            self.add(format_args!(
                r#"<clipPath id="frame-{number}"><rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}"/></clipPath>"#,
            ));
            frames.insert(element.id.as_str(), number);
        }
        frames
    }

    fn element(&mut self, element: &'a Element, frame: Option<usize>) {
        if let Some(frame) = frame {
            self.add(format_args!(r#"<g clip-path="url(#frame-{frame})">"#));
        }
        let [left, top, right, bottom] = element.bounds();
        let (x, y) = ((left + right) / 2., (top + bottom) / 2.);
        let opacity = element.opacity.clamp(0., 100.) / 100.;
        let degrees = element.angle.to_degrees();
        self.add(format_args!(
            r#"<g opacity="{opacity:.2}" transform="rotate({degrees:.2} {x:.2} {y:.2})">"#,
        ));
        match &element.shape {
            Shape::Text(text) => self.text(element, text),
            Shape::Image { file_id, .. } => self.image(element, file_id.as_deref()),
            Shape::Frame { name } => self.frame(element, frame_title(name.as_deref())),
            Shape::Freedraw(stroke) => self.freehand(element, &stroke.pressures),
            Shape::Arrow(line) | Shape::Line(line) => self.line(element, line),
            Shape::Rectangle | Shape::Diamond | Shape::Ellipse | Shape::Embeddable => {
                if let Some(outline) = Outline::of(element) {
                    let mut pen = pen(element);
                    self.fill(element, &outline, &mut pen);
                    self.stroke(element, &pen.draw(&outline), true);
                }
            }
        }
        self.markup.push_str("</g>");
        if frame.is_some() {
            self.markup.push_str("</g>");
        }
    }

    fn stroke(&mut self, element: &Element, path: &str, has_dashes: bool) {
        let Some(color) = &element.stroke_color else {
            return;
        };
        let width = element.stroke_width.clamp(0., 100.);
        let dashes = match element.stroke_style {
            StrokeStyle::Dashed if has_dashes => format!("8 {:.2}", 8. + width),
            StrokeStyle::Dotted if has_dashes => format!("1.5 {:.2}", 6. + width),
            _ => "none".to_owned(),
        };
        self.add(format_args!(
            r#"<path d="{path}" fill="none" stroke="{color}" stroke-width="{width:.2}" stroke-dasharray="{dashes}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        ));
    }

    fn fill(&mut self, element: &Element, outline: &Outline, pen: &mut Pen) {
        let Some(color) = &element.background_color else {
            return;
        };
        let Some(lines) = self.hatch(element, outline) else {
            let mut path = String::new();
            exact(&mut path, outline);
            self.add(format_args!(
                r#"<path d="{path}" fill="{color}" fill-rule="evenodd"/>"#,
            ));
            return;
        };
        let path: String = lines
            .into_iter()
            .map(|(from, to)| pen.line(from, to))
            .collect();
        let width = hatch_width(element) / 2.;
        self.add(format_args!(
            r#"<path d="{path}" fill="none" stroke="{color}" stroke-width="{width:.2}" stroke-linecap="round"/>"#,
        ));
    }

    /// `None` when the shape gets a solid color.
    fn hatch(&mut self, element: &Element, outline: &Outline) -> Option<Vec<(Point, Point)>> {
        if element.fill_style == FillStyle::Solid {
            return None;
        }
        let gap = hatch_width(element) * 4.;
        let corners = outline.corners();
        let mut lines = hatch(&corners, HATCH_ANGLE, gap, &mut self.hatch_room)?;
        match element.fill_style {
            FillStyle::CrossHatch => {
                let angle = HATCH_ANGLE + PI / 2.;
                lines.extend(hatch(&corners, angle, gap, &mut self.hatch_room)?);
            }
            FillStyle::Zigzag => {
                let next = lines.iter().skip(1);
                let back: Vec<_> = lines.iter().zip(next).map(|(a, b)| (a.1, b.0)).collect();
                lines.extend(back);
            }
            FillStyle::Hachure | FillStyle::Solid => {}
        }
        Some(lines)
    }

    fn line(&mut self, element: &Element, line: &Line) {
        let Some(outline) = Outline::of(element) else {
            return;
        };
        let mut pen = pen(element);
        if outline.is_closed {
            self.fill(element, &outline, &mut pen);
        }
        self.stroke(element, &pen.draw(&outline), true);
        let is_arrow = matches!(element.shape, Shape::Arrow(_));
        for (head, is_start) in [(line.start_arrowhead, true), (line.end_arrowhead, false)] {
            if let Some(head) = head.filter(|_| is_arrow)
                && let Some((tip, angle)) = outline.tip(is_start)
            {
                self.arrowhead(element, head, tip, angle, outline.length(), &mut pen);
            }
        }
    }

    fn arrowhead(
        &mut self,
        element: &Element,
        head: Arrowhead,
        tip: Point,
        angle: f64,
        length: f64,
        pen: &mut Pen,
    ) {
        let (size, spread) = match head {
            Arrowhead::Arrow => (30_f64, 20_f64),
            Arrowhead::Bar => (15., 90.),
            Arrowhead::Diamond | Arrowhead::DiamondOutline => (12., 25.),
            _ => (15., 25.),
        };
        let size = size.min(length / 2.);
        let spread = spread.to_radians();
        let left = toward(tip, angle + PI - spread, size);
        let right = toward(tip, angle + PI + spread, size);
        let closed = |corners: [Point; 4]| Outline::polygon(&corners, 0.);
        let (outline, is_filled) = match head {
            Arrowhead::Arrow => {
                let path = pen.line(left, tip) + &pen.line(tip, right);
                return self.stroke(element, &path, false);
            }
            Arrowhead::Bar => {
                let path = pen.line(left, right);
                return self.stroke(element, &path, false);
            }
            Arrowhead::Circle | Arrowhead::CircleOutline => {
                let radius = size / 2.;
                let outline = Outline::ellipse(toward(tip, angle + PI, radius), (radius, radius));
                (outline, head == Arrowhead::Circle)
            }
            Arrowhead::Triangle | Arrowhead::TriangleOutline => {
                (closed([tip, left, right, tip]), head == Arrowhead::Triangle)
            }
            Arrowhead::Diamond | Arrowhead::DiamondOutline => {
                let back = toward(tip, angle + PI, size * 2. * spread.cos());
                (closed([tip, left, back, right]), head == Arrowhead::Diamond)
            }
        };
        let inside = match &element.stroke_color {
            Some(color) if is_filled => color,
            _ => self.background,
        };
        let mut path = String::new();
        exact(&mut path, &outline);
        self.add(format_args!(r#"<path d="{path}" fill="{inside}"/>"#));
        self.stroke(element, &path, false);
    }

    /// Excalidraw makes these lines wider and narrower with the speed of the hand. Here a line has
    /// the width that it has on average.
    fn freehand(&mut self, element: &Element, pressures: &[f64]) {
        let Some(outline) = Outline::of(element) else {
            return;
        };
        if outline.is_closed {
            self.fill(element, &outline, &mut pen(element));
        }
        let Some(color) = &element.stroke_color else {
            return;
        };
        let pressure = match pressures.len() {
            0 => 0.4,
            count => pressures.iter().sum::<f64>() / count as f64,
        };
        let thickness = ((0.5 - 0.6 * (0.5 - pressure)).clamp(0., 1.) * PI / 2.).sin();
        let width = element.stroke_width.clamp(0., 100.) * 4.25 * thickness;
        let mut path = String::new();
        exact(&mut path, &outline);
        if outline.segments.is_empty() {
            path.push_str("h0.01");
        }
        self.add(format_args!(
            r#"<path d="{path}" fill="none" stroke="{color}" stroke-width="{width:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        ));
    }

    fn text(&mut self, element: &Element, text: &Text) {
        let Some(color) = &element.stroke_color else {
            return;
        };
        let (x, y, width, height) = (element.x, element.y, element.width, element.height);
        let is_on_arrow = text.container_id.as_deref();
        if is_on_arrow.is_some_and(|id| self.arrows.contains(id)) {
            let background = self.background;
            self.add(format_args!(
                r#"<rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" fill="{background}"/>"#,
            ));
        }
        let (anchor, x) = match text.text_align {
            TextAlign::Left => ("start", x),
            TextAlign::Center => ("middle", x + width / 2.),
            TextAlign::Right => ("end", x + width),
        };
        let size = text.font_size.clamp(1., 2000.);
        let line_height = size * text.line_height.clamp(0.5, 5.);
        let baseline = (line_height - size * (ASCENT + DESCENT)) / 2. + size * ASCENT;
        let family = font_family(text.font_family);
        for (row, line) in text.text.lines().enumerate() {
            let y = y + row as f64 * line_height + baseline;
            let line = encode_text(line);
            self.add(format_args!(
                r#"<text xml:space="preserve" x="{x:.2}" y="{y:.2}" font-family="{family}" font-size="{size:.2}" fill="{color}" text-anchor="{anchor}">{line}</text>"#,
            ));
        }
    }

    fn image(&mut self, element: &Element, file: Option<&str>) {
        let (x, y, width, height) = (element.x, element.y, element.width, element.height);
        let content = file.and_then(|id| self.drawing.files.get(id)?.shown());
        let shown = shown(element);
        let whole = [0., 0., 1., 1.];
        let part = shown
            .crop
            .filter(|_| self.cropped == Cropped::OnlyWhatShows);
        let file = match (content, part) {
            (Some(Content::Pixels(address)), Some(crop)) => {
                part_of(address, crop).map(|(address, held)| (File::Pixels(address.into()), held))
            }
            (Some(Content::Pixels(address)), None) => Some((File::Pixels(address.into()), whole)),
            (Some(Content::Shapes(shapes)), None) => Some((File::Shapes(shapes), whole)),
            // A shape reaches out of the part that shows, so it would tell what was cropped away.
            (Some(Content::Shapes(_)), Some(_)) | (None, _) => None,
        };
        let file = file.filter(|(file, _)| {
            let (room, size) = match file {
                File::Pixels(address) => (&mut self.picture_room, address.len()),
                File::Shapes(shapes) => (&mut self.shape_room, shapes.markup.len()),
            };
            let left = room.checked_sub(size);
            *room = left.unwrap_or(*room);
            left.is_some()
        });
        match file {
            Some((file, held)) => {
                let Shown {
                    whole: [left, top, right, bottom],
                    crop,
                    is_mirrored,
                } = shown;
                if crop.is_some() {
                    let number = self.crops;
                    self.crops += 1;
                    self.add(format_args!(
                        r#"<clipPath id="crop-{number}"><rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}"/></clipPath><g clip-path="url(#crop-{number})">"#,
                    ));
                }
                let [across, down] = is_mirrored.map(|is_mirrored| if is_mirrored { -1 } else { 1 });
                let (x, y) = (
                    if is_mirrored[0] { right } else { left },
                    if is_mirrored[1] { bottom } else { top },
                );
                let (width, height) = (right - left, bottom - top);
                let [from_x, from_y, to_x, to_y] = held;
                let (inner_x, inner_y) = (from_x * width, from_y * height);
                let (width, height) = ((to_x - from_x) * width, (to_y - from_y) * height);
                let turn = format!("translate({x:.2} {y:.2}) scale({across} {down})");
                match file {
                    File::Pixels(address) => {
                        let address = encode_double_quoted_attribute(&address);
                        self.add(format_args!(
                            r#"<image transform="{turn}" x="{inner_x:.2}" y="{inner_y:.2}" width="{width:.2}" height="{height:.2}" preserveAspectRatio="none" href="{address}"/>"#,
                        ));
                    }
                    File::Shapes(Shapes {
                        markup,
                        width: wide,
                        height: high,
                    }) => self.add(format_args!(
                        r#"<g transform="{turn}"><svg xmlns:xlink="http://www.w3.org/1999/xlink" width="{width:.2}" height="{height:.2}" viewBox="0 0 {wide} {high}" preserveAspectRatio="none">{markup}</svg></g>"#,
                    )),
                }
                if crop.is_some() {
                    self.markup.push_str("</g>");
                }
            }
            None => self.add(format_args!(
                r#"<rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" fill="{FRAME_COLOR}" fill-opacity="0.3"/>"#,
            )),
        }
    }

    fn frame(&mut self, element: &Element, name: &str) {
        let (x, y, width, height) = (element.x, element.y, element.width, element.height);
        self.add(format_args!(
            r#"<rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" rx="{FRAME_RADIUS}" fill="none" stroke="{FRAME_COLOR}" stroke-width="2"/>"#,
        ));
        let name = encode_text(name);
        let number = self.names;
        self.names += 1;
        let [left, top, right, bottom] = name_area(element);
        let (width, height) = (right - left, bottom - top);
        self.add(format_args!(
            r#"<clipPath id="name-{number}"><rect x="{left:.2}" y="{top:.2}" width="{width:.2}" height="{height:.2}"/></clipPath>"#,
        ));
        let above = y - FRAME_NAME_SIZE / 2.;
        self.add(format_args!(
            r#"<text x="{x:.2}" y="{above:.2}" font-family="{FRAME_NAME_FONT}" font-size="{FRAME_NAME_SIZE}" fill="{FRAME_NAME_COLOR}" clip-path="url(#name-{number})">{name}</text>"#,
        ));
    }
}

/// Text as it can stand in XML, which has no place for most control characters.
fn encode_text(text: &str) -> Cow<'_, str> {
    let is_refused = |character: char| {
        matches!(character, '\u{fffe}' | '\u{ffff}')
            || (character < ' ' && !matches!(character, '\t' | '\n' | '\r'))
    };
    if text.contains(is_refused) {
        html_escape::encode_text(&text.replace(is_refused, ""))
            .into_owned()
            .into()
    } else {
        html_escape::encode_text(text)
    }
}

fn hatch_width(element: &Element) -> f64 {
    element.stroke_width.clamp(0.5, 100.)
}

fn pen(element: &Element) -> Pen {
    let is_solid = element.stroke_style == StrokeStyle::Solid;
    Pen::new(element.seed, element.roughness, is_solid)
}

/// The fonts of Excalidraw by number, and after each what computers have that looks like it.
pub(crate) fn font_family(number: u32) -> &'static str {
    match number {
        2 | 9 => "Helvetica, Liberation Sans, Arial, sans-serif",
        3 | 8 => "Cascadia Code, Comic Shanns, Menlo, Consolas, monospace",
        6 => "Nunito, Avenir Next, Helvetica, Arial, sans-serif",
        7 => "Lilita One, Arial Rounded MT Bold, Impact, sans-serif",
        _ => USUAL_FONT,
    }
}
