use language::tr;
use std::{collections::HashMap, str::FromStr};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{
    Area, Background, BackgroundStyle, Canvas, Color, Content, Edge, End, Node, Preset, Side,
};

/// Farther out, the places on the screen are not exact any more.
const FARTHEST: f64 = 1e7;
const LARGEST: f64 = 1e6;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{}", tr!("The file is not valid JSON: {error}", error = .0))]
    Json(#[from] serde_json::Error),
}

type Fields = Map<String, Value>;

#[derive(Default, Deserialize)]
#[serde(default)]
struct File {
    nodes: Vec<Value>,
    edges: Vec<Value>,
}

impl FromStr for Canvas {
    type Err = ReadError;

    /// An empty file is an empty canvas.
    fn from_str(text: &str) -> Result<Self, ReadError> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let file: File = serde_json::from_str(text)?;
        let nodes: Vec<_> = file.nodes.iter().filter_map(read_node).collect();
        let mut places = HashMap::new();
        for (place, node) in nodes.iter().enumerate() {
            places.entry(node.id.as_str()).or_insert(place);
        }
        let edges = file.edges.iter();
        let edges = edges.filter_map(|edge| read_edge(edge, &places)).collect();
        Ok(Self { nodes, edges })
    }
}

fn read_node(node: &Value) -> Option<Node> {
    let fields = node.as_object()?;
    let place = |key| Some(fields.get(key)?.as_f64()?.clamp(-FARTHEST, FARTHEST));
    let size = |key| Some(fields.get(key)?.as_f64()?.clamp(1., LARGEST));
    let content = match text(fields, "type")? {
        "text" => Content::Text(text(fields, "text").unwrap_or_default().to_owned()),
        "file" => Content::File {
            path: text(fields, "file")?.to_owned(),
            subpath: some_text(fields, "subpath")
                .map(|subpath| subpath.strip_prefix('#').unwrap_or(&subpath).to_owned()),
        },
        "link" => Content::Link(text(fields, "url")?.to_owned()),
        "group" => Content::Group {
            label: some_text(fields, "label"),
            background: some_text(fields, "background").map(|path| Background {
                path,
                style: match text(fields, "backgroundStyle") {
                    Some("ratio") => BackgroundStyle::Ratio,
                    Some("repeat") => BackgroundStyle::Repeat,
                    _ => BackgroundStyle::Cover,
                },
            }),
        },
        other => Content::Unknown(other.to_owned()),
    };
    Some(Node {
        id: text(fields, "id")?.to_owned(),
        area: Area {
            x: place("x")?,
            y: place("y")?,
            width: size("width")?,
            height: size("height")?,
        },
        color: read_color(fields),
        content,
    })
}

fn read_edge(edge: &Value, places: &HashMap<&str, usize>) -> Option<Edge> {
    let fields = edge.as_object()?;
    let end = |node, side, shape, has_arrow| {
        Some(End {
            node: *places.get(text(fields, node)?)?,
            side: match text(fields, side) {
                Some("top") => Some(Side::Top),
                Some("right") => Some(Side::Right),
                Some("bottom") => Some(Side::Bottom),
                Some("left") => Some(Side::Left),
                _ => None,
            },
            has_arrow: match text(fields, shape) {
                Some("arrow") => true,
                Some("none") => false,
                _ => has_arrow,
            },
        })
    };
    Some(Edge {
        id: text(fields, "id").unwrap_or_default().to_owned(),
        from: end("fromNode", "fromSide", "fromEnd", false)?,
        to: end("toNode", "toSide", "toEnd", true)?,
        color: read_color(fields),
        label: some_text(fields, "label"),
    })
}

fn read_color(fields: &Fields) -> Option<Color> {
    color_of(text(fields, "color")?)
}

pub(crate) fn color_of(name: &str) -> Option<Color> {
    let preset = match name {
        "1" => Preset::Red,
        "2" => Preset::Orange,
        "3" => Preset::Yellow,
        "4" => Preset::Green,
        "5" => Preset::Cyan,
        "6" => Preset::Purple,
        other => return read_hex(other).map(Color::Rgb),
    };
    Some(Color::Preset(preset))
}

fn read_hex(color: &str) -> Option<[u8; 3]> {
    let digits = color.strip_prefix('#')?.chars();
    let digits: Option<Vec<_>> = digits.map(|digit| digit.to_digit(16)).collect();
    let digits = digits?;
    let pair = |high: u32, low: u32| (high * 16 + low) as u8;
    match *digits {
        [r, g, b] | [r, g, b, _] => Some([pair(r, r), pair(g, g), pair(b, b)]),
        [r, s, g, h, b, c] | [r, s, g, h, b, c, _, _] => Some([pair(r, s), pair(g, h), pair(b, c)]),
        _ => None,
    }
}

fn text<'a>(fields: &'a Fields, key: &str) -> Option<&'a str> {
    fields.get(key)?.as_str()
}

fn some_text(fields: &Fields, key: &str) -> Option<String> {
    let text = text(fields, key)?;
    (!text.is_empty()).then(|| text.to_owned())
}
