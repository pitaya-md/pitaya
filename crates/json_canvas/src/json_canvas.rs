//! Files in the open format [JSON Canvas](https://jsoncanvas.org) 1.0: cards with text, files and
//! links on an endless page, groups around them, and arrows between them.

mod arrow;
mod cards;
mod change;
mod read;

pub use arrow::{Arrow, Place};
pub use cards::{Card, Says, Written, cards};
pub use change::{Change, Edit, edits};
pub use read::ReadError;

language::translations!();

/// What a file shows. Something in it that cannot be shown is left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Canvas {
    /// From the lowest to the topmost.
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub area: Area,
    pub color: Option<Color>,
    pub content: Content,
}

/// The place of a node on the page. Its size is never zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Markdown.
    Text(String),
    File {
        /// From the folder of the vault.
        path: String,
        /// A heading or a block, without the `#` in front.
        subpath: Option<String>,
    },
    Link(String),
    Group {
        label: Option<String>,
        background: Option<Background>,
    },
    /// A type that the format does not have yet.
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    /// From the folder of the vault.
    pub path: String,
    pub style: BackgroundStyle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundStyle {
    #[default]
    Cover,
    Ratio,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Preset(Preset),
    /// Red, green and blue.
    Rgb([u8; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Purple,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from: End,
    pub to: End,
    pub color: Option<Color>,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    /// The place of the node in [`Canvas::nodes`].
    pub node: usize,
    /// The nearest side when there is none.
    pub side: Option<Side>,
    pub has_arrow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Area {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    /// The left, top, right and bottom.
    pub fn sides(&self) -> [f64; 4] {
        [self.x, self.y, self.right(), self.bottom()]
    }
}

impl Canvas {
    /// The left, top, right and bottom of all nodes. `None` for an empty canvas.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        let sides = self.nodes.iter().map(|node| node.area.sides());
        sides.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
    }

    pub fn arrow(&self, edge: &Edge) -> Arrow {
        Arrow::between(
            (&self.nodes[edge.from.node].area, edge.from.side),
            (&self.nodes[edge.to.node].area, edge.to.side),
        )
    }
}
