//! SVG pictures. What shows is written anew from what an SVG draws, so that nothing else in it, such
//! as scripts or addresses, gets into the picture of the drawing.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Cursor,
    sync::Mutex,
    thread,
};

use image::ImageReader;
use system_fonts::system_fonts;
use usvg::{
    ImageHrefResolver, Indent, Options, Tree, WriteOptions,
    roxmltree::{Document, Node, NodeId, ParsingOptions},
};

use crate::picture::MOST_PIXELS;

/// About how many bytes an SVG may have after everything that it uses more than once is written out.
/// A few lines can use each other so often that they take many gigabytes.
const MOST_WEIGHT: u64 = 32_000_000;
/// A letter becomes a shape.
const WEIGHT_OF_LETTER: u64 = 50;
const MOST_WRITTEN: usize = 8 << 20;
const DEEPEST: usize = 1000;
/// SVG is read by functions that call themselves.
const STACK: usize = 16 << 20;

/// What an SVG draws.
#[derive(Debug)]
pub(crate) struct Shapes {
    /// The markup inside of the `<svg>` element, without words or addresses.
    pub markup: String,
    pub width: f64,
    pub height: f64,
}

impl Shapes {
    /// `None` for what is no SVG, and for one that would take too much memory.
    pub fn read(svg: &[u8]) -> Option<Self> {
        let svg = str::from_utf8(svg).ok()?;
        thread::scope(|scope| {
            let worker = thread::Builder::new()
                .name("svg".into())
                .stack_size(STACK)
                .spawn_scoped(scope, || read(svg));
            worker.ok()?.join().ok()?
        })
    }
}

fn read(svg: &str) -> Option<Shapes> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(svg, options).ok()?;
    if Scale::default().weigh(&document)? > MOST_WEIGHT {
        return None;
    }

    // Only pictures that the SVG carries, all of them together within the limit. `None` when there
    // is one that cannot show.
    let left = Mutex::new(Some(MOST_PIXELS));
    let resolve = ImageHrefResolver::default_data_resolver();
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|kind, data, options| {
                let mut left = left.lock().ok()?;
                let is_known = matches!(
                    kind,
                    "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
                );
                *left = left
                    .filter(|_| is_known)
                    .and_then(|left| left.checked_sub(pixels(&data)?));
                left.and_then(|_| resolve(kind, data, options))
            }),
        },
        fontdb: if svg.contains("text") {
            system_fonts()
        } else {
            Default::default()
        },
        ..Options::default()
    };
    let tree = Tree::from_xmltree(&document, &options).ok()?;
    drop(options);
    left.into_inner().ok()??;

    // The names in one picture must not be those in another.
    let mut name = DefaultHasher::new();
    svg.hash(&mut name);
    let written = tree.to_string(&WriteOptions {
        id_prefix: Some(format!("svg-{:x}-", name.finish())),
        indent: Indent::None,
        ..WriteOptions::default()
    });
    if written.len() > MOST_WRITTEN {
        return None;
    }
    let start = written.find('>')? + 1;
    let markup = written[start..]
        .trim_end()
        .strip_suffix("</svg>")
        .unwrap_or_default();
    let size = tree.size();
    Some(Shapes {
        markup: markup.to_owned(),
        width: size.width().into(),
        height: size.height().into(),
    })
}

fn pixels(picture: &[u8]) -> Option<u64> {
    let reader = ImageReader::new(Cursor::new(picture)).with_guessed_format();
    let (width, height) = reader.ok()?.into_dimensions().ok()?;
    Some(u64::from(width) * u64::from(height))
}

/// Tells how large an SVG gets, without writing it out.
#[derive(Default)]
struct Scale<'a> {
    names: HashMap<&'a str, NodeId>,
    /// `None` while an element is being weighed: one that uses itself is left out.
    weights: HashMap<NodeId, Option<u64>>,
}

impl<'a> Scale<'a> {
    fn weigh(mut self, document: &'a Document<'a>) -> Option<u64> {
        let named = document.descendants();
        self.names = named
            .filter_map(|node| Some((node.attribute("id")?, node.id())))
            .collect();
        let whole = self.weight(document.root_element(), 0)?;
        // A rule can be for every element.
        let mut all = whole;
        for style in document
            .descendants()
            .filter(|node| node.has_tag_name("style"))
        {
            for rules in style.children().filter_map(|child| child.text()) {
                if rules.contains("marker-") || rules.contains("marker:") {
                    return None;
                }
                for name in names(rules) {
                    let used = self.named(document, name, 0)?;
                    all = all.saturating_add(whole.saturating_mul(used));
                }
            }
        }
        Some(all)
    }

    /// `None` for what is too deep to read, and for marks of lines that could have marks themselves.
    fn weight(&mut self, node: Node<'a, 'a>, depth: usize) -> Option<u64> {
        if let Some(weight) = self.weights.get(&node.id()) {
            return Some(weight.unwrap_or(0));
        }
        if depth > DEEPEST {
            return None;
        }
        self.weights.insert(node.id(), None);
        let document = node.document();
        let mut weight = 1_u64;
        let mut marks = 0_u64;
        for attribute in node.attributes() {
            let (name, value) = (attribute.name(), attribute.value());
            weight = weight.saturating_add(value.len() as u64);
            let used = names(value).chain(value.strip_prefix('#').filter(|_| name == "href"));
            for used in used {
                let used = self.named(document, used, depth)?;
                if name.starts_with("marker") || (name == "style" && value.contains("marker")) {
                    marks = marks.saturating_add(used);
                } else {
                    weight = weight.saturating_add(used);
                }
            }
        }
        for child in node.children() {
            let child = if child.is_text() {
                child
                    .text()
                    .map_or(0, |text| text.len() as u64 * WEIGHT_OF_LETTER)
            } else if child.is_element() && !child.has_tag_name("style") {
                self.weight(child, depth + 1)?
            } else {
                0
            };
            weight = weight.saturating_add(child);
        }
        if marks > 0 {
            // Each corner of a line in it can have one.
            if node.descendants().any(|node| node.has_tag_name("marker")) {
                return None;
            }
            weight = weight.saturating_mul(marks.saturating_add(1));
        }
        self.weights.insert(node.id(), Some(weight));
        Some(weight)
    }

    fn named(&mut self, document: &'a Document<'a>, name: &str, depth: usize) -> Option<u64> {
        let node = self.names.get(name).and_then(|id| document.get_node(*id));
        let node = node.filter(|node| !is_gradient(node));
        node.map_or(Some(0), |node| self.weight(node, depth + 1))
    }
}

/// These have no shapes, and drawings use them everywhere.
fn is_gradient(node: &Node) -> bool {
    matches!(node.tag_name().name(), "linearGradient" | "radialGradient")
}

/// What a value names with `url(#…)`.
fn names(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|rest| {
        let is_around = |letter: char| letter.is_whitespace() || matches!(letter, '"' | '\'');
        let rest = rest.trim_start_matches(is_around).strip_prefix('#')?;
        rest.split([')', '"', '\'', ' ']).next()
    })
}
