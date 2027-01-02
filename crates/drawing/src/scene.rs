use crate::svg::name_area;
use crate::{
    picture::{SVG_KIND, is_picture, svg_in},
    shapes::Shapes,
};
use language::tr;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, value::RawValue};
use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    sync::{Arc, OnceLock},
};

pub(crate) const SCHEMA: &str = "pitaya.drawing";
const OLD_SCHEMA: &str = "cortex.drawing";
const VERSION: u64 = 1;
const ENGINE: &str = "excalidraw";
const UNTITLED: &str = "Drawing";
/// Beyond this a coordinate says nothing about where something was drawn.
const FARTHEST: f64 = 1e6;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("the drawing is not valid JSON: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error("{}", tr!("the block holds no drawing that this version can read"))]
    Unsupported,
}

/// A drawing as it is in a note.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub id: String,
    pub title: String,
    pub(crate) background: Option<String>,
    pub(crate) elements: Vec<Arc<Element>>,
    pub(crate) files: Files,
}

/// The files of a drawing by their ids. Images show them.
pub(crate) type Files = Arc<HashMap<String, File>>;

/// Copies share the text, which can be megabytes.
#[derive(Clone, Debug)]
pub(crate) struct File {
    /// Its JSON to the letter.
    pub source: Arc<str>,
    address: Option<Address>,
    /// `None` for all but SVG. It is read when it has to show for the first time.
    shapes: Option<Arc<OnceLock<Option<Shapes>>>>,
}

/// How a file shows.
#[derive(Clone, Copy)]
pub(crate) enum Content<'a> {
    /// A `data:` address.
    Pixels(&'a str),
    Shapes(&'a Shapes),
}

#[derive(Clone, Debug)]
enum Address {
    /// Where the source has it.
    In(Range<usize>),
    /// It has escapes in the source.
    Apart(Arc<str>),
}

impl File {
    pub fn new(source: &str) -> Self {
        #[derive(Deserialize)]
        struct Source<'a> {
            #[serde(borrow, rename = "dataURL")]
            address: Cow<'a, str>,
        }
        let content = serde_json::from_str::<Source>(source).ok();
        let address = content.map(|content| content.address);
        let is_svg = address
            .as_ref()
            .is_some_and(|address| address.starts_with(SVG_KIND));
        let address = address.filter(|address| is_svg || is_picture(address));
        Self {
            source: source.into(),
            shapes: is_svg.then(Arc::default),
            address: address.map(|address| match address {
                Cow::Borrowed(address) => Address::In(range_in(source, address)),
                Cow::Owned(address) => Address::Apart(address.into()),
            }),
        }
    }

    /// `None` when it cannot show.
    pub fn shown(&self) -> Option<Content<'_>> {
        let address = self.address()?;
        let Some(shapes) = &self.shapes else {
            return Some(Content::Pixels(address));
        };
        let read = || svg_in(address).and_then(|svg| Shapes::read(&svg));
        shapes.get_or_init(read).as_ref().map(Content::Shapes)
    }

    fn address(&self) -> Option<&str> {
        match self.address.as_ref()? {
            Address::In(range) => self.source.get(range.clone()),
            Address::Apart(address) => Some(address),
        }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        match (self.address(), other.address()) {
            (Some(one), Some(other)) => one == other,
            _ => self.source == other.source,
        }
    }
}

/// Where a part is that was borrowed from the whole.
pub(crate) fn range_in(whole: &str, part: &str) -> Range<usize> {
    let start = part.as_ptr() as usize - whole.as_ptr() as usize;
    start..start + part.len()
}

pub(crate) fn title_of(title: &Value) -> &str {
    let title = title.as_str().map(str::trim).unwrap_or_default();
    if title.is_empty() { UNTITLED } else { title }
}

/// Reads the files of a drawing or of the clipboard. Anything else than an object has none. Those
/// that are known already are not read again.
pub(crate) fn files(source: Option<&RawValue>, known: &Files) -> Files {
    let files = source
        .and_then(|source| serde_json::from_str::<HashMap<String, &RawValue>>(source.get()).ok());
    let files = files.into_iter().flatten().map(|(id, source)| {
        let source = source.get();
        let file = known.get(&id).filter(|file| &*file.source == source);
        let file = file.cloned().unwrap_or_else(|| File::new(source));
        (id, file)
    });
    Arc::new(files.collect())
}

#[derive(Deserialize)]
struct Envelope<'a> {
    schema: String,
    version: u64,
    engine: String,
    id: String,
    #[serde(default)]
    title: Value,
    #[serde(borrow)]
    scene: Scene<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene<'a> {
    elements: Option<Vec<Value>>,
    #[serde(default)]
    app_state: Value,
    #[serde(borrow)]
    files: Option<&'a RawValue>,
}

impl Drawing {
    /// Elements that cannot be read are left out, as Excalidraw does.
    pub fn parse(content: &str) -> Result<Self, Error> {
        Self::parse_again(content, &Files::default())
    }

    pub(crate) fn parse_again(content: &str, known: &Files) -> Result<Self, Error> {
        let envelope: Envelope = serde_json::from_str(content.trim())?;
        let is_known = is_schema(&envelope.schema)
            && envelope.version == VERSION
            && envelope.engine == ENGINE
            && !envelope.id.is_empty();
        if !is_known {
            return Err(Error::Unsupported);
        }
        let title = title_of(&envelope.title);
        let scene = envelope.scene;
        let elements = scene.elements.into_iter().flatten();
        let elements = elements
            .filter_map(|element| serde_json::from_value::<Element>(element).ok())
            .filter(Element::is_shown)
            .map(Arc::new)
            .collect();
        Ok(Self {
            id: envelope.id,
            title: title.to_owned(),
            background: scene
                .app_state
                .get("viewBackgroundColor")
                .and_then(Value::as_str)
                .and_then(color),
            elements,
            files: files(scene.files, known),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// The texts that show, each with its place: left, top, right and bottom.
    pub fn words(&self) -> impl Iterator<Item = (&str, [f64; 4])> {
        self.elements.iter().filter_map(|element| {
            let (text, area) = match &element.shape {
                Shape::Text(text) => (text.original(), element.bounds()),
                Shape::Frame { name } => (name.as_deref()?, name_area(element)),
                _ => return None,
            };
            let is_shown = element.opacity > 0. && !text.trim().is_empty();
            is_shown.then_some((text, area))
        })
    }
}

fn is_schema(name: &str) -> bool {
    [SCHEMA, OLD_SCHEMA].contains(&name)
}

/// Which drawing the content of a block is, without reading its elements.
pub fn id_of(content: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Head {
        schema: String,
        version: u64,
        engine: String,
        id: String,
    }
    let head: Head = serde_json::from_str(content.trim()).ok()?;
    let is_known = is_schema(&head.schema) && head.version == VERSION && head.engine == ENGINE;
    (is_known && !head.id.is_empty()).then_some(head.id)
}

/// A color without anything that could be more than one, such as an address. `None` is for what
/// does not show.
fn color(value: &str) -> Option<String> {
    let is_plain =
        |character: char| character.is_ascii_alphanumeric() || "#(),.% ".contains(character);
    let shows = !value.is_empty() && value != "transparent" && !value.contains("url");
    (shows && value.chars().all(is_plain)).then(|| value.to_owned())
}

fn some_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(color))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FillStyle {
    Hachure,
    CrossHatch,
    Zigzag,
    #[default]
    #[serde(other)]
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StrokeStyle {
    Dashed,
    Dotted,
    #[default]
    #[serde(other)]
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum TextAlign {
    Center,
    Right,
    #[default]
    #[serde(other)]
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Arrowhead {
    Bar,
    #[serde(alias = "dot")]
    Circle,
    CircleOutline,
    Triangle,
    TriangleOutline,
    Diamond,
    DiamondOutline,
    #[serde(other)]
    Arrow,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Line {
    pub points: Vec<(f64, f64)>,
    pub start_arrowhead: Option<Arrowhead>,
    pub end_arrowhead: Option<Arrowhead>,
    /// Which shapes the ends stay at.
    pub start_binding: Value,
    pub end_binding: Value,
    /// Only right angles.
    pub elbowed: Value,
    /// The parts of such an arrow that somebody moved.
    pub fixed_segments: Value,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Text {
    pub text: String,
    #[serde(default = "Text::default_size")]
    pub font_size: f64,
    #[serde(default)]
    pub font_family: u32,
    #[serde(default)]
    pub text_align: TextAlign,
    #[serde(default = "Text::default_line_height")]
    pub line_height: f64,
    pub container_id: Option<String>,
    /// The text before it was broken into the lines that fit into a shape.
    #[serde(default)]
    pub original_text: Value,
    #[serde(default)]
    pub vertical_align: Value,
}

impl Text {
    pub fn original(&self) -> &str {
        let original = self.original_text.as_str();
        original
            .filter(|original| !original.is_empty())
            .unwrap_or(&self.text)
    }

    fn default_size() -> f64 {
        20.
    }

    fn default_line_height() -> f64 {
        1.25
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Stroke {
    pub points: Vec<(f64, f64)>,
    pub pressures: Vec<f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Shape {
    Rectangle,
    Diamond,
    Ellipse,
    Line(Line),
    Arrow(Line),
    Freedraw(Stroke),
    Text(Text),
    Image {
        #[serde(rename = "fileId")]
        file_id: Option<String>,
        /// The part of the file that shows.
        #[serde(default)]
        crop: Value,
        /// Below zero for a side that is the other way round.
        #[serde(default)]
        scale: Value,
    },
    Frame {
        name: Option<String>,
    },
    /// Pages from the web, of which only the place shows.
    #[serde(alias = "iframe")]
    Embeddable,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Element {
    #[serde(default)]
    pub id: String,
    #[serde(flatten)]
    pub shape: Shape,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub angle: f64,
    #[serde(default, deserialize_with = "some_color")]
    pub stroke_color: Option<String>,
    #[serde(default, deserialize_with = "some_color")]
    pub background_color: Option<String>,
    #[serde(default)]
    pub fill_style: FillStyle,
    #[serde(default = "Element::default_stroke_width")]
    pub stroke_width: f64,
    #[serde(default)]
    pub stroke_style: StrokeStyle,
    #[serde(default)]
    pub roughness: f64,
    #[serde(default = "Element::default_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub roundness: Value,
    #[serde(default)]
    pub seed: i64,
    pub frame_id: Option<String>,
    #[serde(default)]
    pub group_ids: Value,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    link: Value,
    #[serde(default)]
    is_deleted: bool,
}

impl Element {
    fn default_stroke_width() -> f64 {
        1.
    }

    fn default_opacity() -> f64 {
        100.
    }

    pub fn link(&self) -> Option<&str> {
        let link = self.link.as_str().map(str::trim);
        link.filter(|link| !link.is_empty())
    }

    pub fn is_rounded(&self) -> bool {
        !self.roundness.is_null()
    }

    pub fn points(&self) -> &[(f64, f64)] {
        match &self.shape {
            Shape::Line(line) | Shape::Arrow(line) => &line.points,
            Shape::Freedraw(stroke) => &stroke.points,
            _ => &[],
        }
    }

    pub fn is_shown(&self) -> bool {
        let numbers = [self.x, self.y, self.width, self.height];
        let points = self.points().iter().flat_map(|(x, y)| [*x, *y]);
        !self.is_deleted
            && numbers
                .into_iter()
                .chain(points)
                .all(|number| number.abs() < FARTHEST)
    }

    /// The corners of the box around the element, turned with it.
    pub fn turned_corners(&self) -> [(f64, f64); 4] {
        let [left, top, right, bottom] = self.bounds();
        [(left, top), (right, top), (right, bottom), (left, bottom)]
            .map(|corner| self.turned(corner, self.angle))
    }

    /// Where a point gets when it turns around the center of the element.
    pub fn turned(&self, point: (f64, f64), angle: f64) -> (f64, f64) {
        turned(point, self.center(), angle)
    }

    pub fn center(&self) -> (f64, f64) {
        let [left, top, right, bottom] = self.bounds();
        ((left + right) / 2., (top + bottom) / 2.)
    }

    /// The box around the element before it is turned: left, top, right and bottom.
    pub fn bounds(&self) -> [f64; 4] {
        let points = self.points();
        if points.is_empty() {
            let (right, bottom) = (self.x + self.width, self.y + self.height);
            return [self.x, self.y, right, bottom];
        }
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        points.iter().fold(start, |around, (x, y)| {
            let (x, y) = (self.x + x, self.y + y);
            let [left, top, right, bottom] = around;
            [left.min(x), top.min(y), right.max(x), bottom.max(y)]
        })
    }
}

/// Where a point gets when it turns around another.
pub fn turned((x, y): (f64, f64), center: (f64, f64), angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.sin_cos();
    let (x, y) = (x - center.0, y - center.1);
    (center.0 + x * cos - y * sin, center.1 + x * sin + y * cos)
}
