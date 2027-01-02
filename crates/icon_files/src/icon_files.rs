//! Checks the icons that themes bring, which come from strangers, and writes them again with only
//! their shapes.

use language::tr;
use std::sync::Arc;

use usvg::{
    Color, Fill, Group, ImageHrefResolver, Node, Options, Paint, Path, Stroke, Tree, WriteOptions,
    roxmltree::{Document, ParsingOptions},
};

language::translations!();

/// For one icon.
pub const MOST_BYTES: usize = 64 * 1024;
/// For one theme.
pub const MOST_FILES: usize = 64;

/// A shape can be used many times, so the icon that is written can be larger than its file.
const MOST_WRITTEN: usize = 4 * MOST_BYTES;
const MOST_NODES: u32 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum IconError {
    #[error("{}", tr!("the file is damaged or not an SVG"))]
    Broken,
    #[error("{}", tr!("the icon is too large"))]
    TooLarge,
    /// An icon has a single color and takes the size of its place, so that it is only a shape.
    #[error("{}", tr!("the icon has text, pictures or effects"))]
    NotOnlyShapes,
    #[error("{}", tr!("the icon shows nothing"))]
    Empty,
}

/// A square SVG with nothing but shapes, of which only the opacity counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconFile {
    bytes: Arc<[u8]>,
    has_one_color: bool,
}

impl IconFile {
    pub fn read(bytes: &[u8]) -> Result<Self, IconError> {
        if bytes.len() > MOST_BYTES {
            return Err(IconError::TooLarge);
        }
        let source = str::from_utf8(bytes).map_err(|_| IconError::Broken)?;
        let options = ParsingOptions {
            allow_dtd: true,
            nodes_limit: MOST_NODES,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(source, options);
        let document = document.map_err(|_| IconError::Broken)?;
        let mut names = document.descendants().map(|node| node.tag_name().name());
        if names.any(|name| ["text", "image", "filter", "mask", "pattern"].contains(&name)) {
            return Err(IconError::NotOnlyShapes);
        }
        let options = Options {
            // Without it an address could be a file of this computer.
            image_href_resolver: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Options::default()
        };
        let tree = Tree::from_xmltree(&document, &options).map_err(|_| IconError::Broken)?;
        if !shows(tree.root(), &tree) {
            return Err(IconError::Empty);
        }
        let icon = squared(&tree).ok_or(IconError::Broken)?;
        match icon.len() <= MOST_WRITTEN {
            true => Ok(Self {
                bytes: icon.into_bytes().into(),
                has_one_color: has_one_color(tree.root()),
            }),
            false => Err(IconError::TooLarge),
        }
    }

    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    /// Whether it looks the same as only a shape. The others lose what their colors tell apart.
    pub fn has_one_color(&self) -> bool {
        self.has_one_color
    }
}

fn has_one_color(root: &Group) -> bool {
    fn visit(group: &Group, colors: &mut Vec<Option<Color>>) {
        for node in group.children() {
            match node {
                Node::Group(group) => visit(group, colors),
                Node::Path(path) if path.is_visible() => {
                    let fill = path.fill().filter(|fill| fill.opacity().get() > 0.);
                    let stroke = path.stroke().filter(|stroke| stroke.opacity().get() > 0.);
                    let paints = [fill.map(Fill::paint), stroke.map(Stroke::paint)];
                    colors.extend(paints.into_iter().flatten().map(|paint| match paint {
                        Paint::Color(color) => Some(*color),
                        _ => None,
                    }));
                }
                _ => {}
            }
        }
    }
    let mut colors = Vec::new();
    visit(root, &mut colors);
    colors.first().is_some_and(Option::is_some) && colors.windows(2).all(|pair| pair[0] == pair[1])
}

/// Whether any shape has something to see inside the icon.
fn shows(group: &Group, tree: &Tree) -> bool {
    group.opacity().get() > 0.
        && group.children().iter().any(|node| match node {
            Node::Group(group) => shows(group, tree),
            Node::Path(path) => path_shows(path, tree),
            Node::Image(_) | Node::Text(_) => false,
        })
}

fn path_shows(path: &Path, tree: &Tree) -> bool {
    let is_filled = path.fill().is_some_and(|fill| fill.opacity().get() > 0.);
    let is_drawn = path
        .stroke()
        .is_some_and(|stroke| stroke.opacity().get() > 0.);
    let bounds = path.abs_stroke_bounding_box();
    let is_inside = bounds.right() > 0.
        && bounds.bottom() > 0.
        && bounds.left() < tree.size().width()
        && bounds.top() < tree.size().height();
    path.is_visible() && (is_filled || is_drawn) && is_inside
}

/// The colors do not count, and without them the same shape is the same file.
fn in_black(shapes: &str) -> String {
    let mut parts = shapes.split("=\"#");
    let mut black = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        black.push_str("=\"#000000");
        black.push_str(&part[part.find('"').unwrap_or(part.len())..]);
    }
    black
}

/// The icon in the middle of a square, because its place is one.
fn squared(tree: &Tree) -> Option<String> {
    let written = tree.to_string(&WriteOptions::default());
    let (width, height) = (tree.size().width(), tree.size().height());
    let side = width.max(height);
    let (left, top) = ((width - side) / 2., (height - side) / 2.);
    let shapes = in_black(&written[written.find(" xmlns=")?..]);
    Some(format!(
        r#"<svg width="{side}" height="{side}" viewBox="{left} {top} {side} {side}"{shapes}"#
    ))
}
