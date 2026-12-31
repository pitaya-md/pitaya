use css::Color;
use markdown::Alignment;
use theme::TextLook;

/// A note as it leaves the app. It holds no markup of the note, only what a reader sees, so what
/// draws it has nothing left to clean.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
    /// In the order of their first references, which count from 0.
    pub footnotes: Vec<Vec<Block>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading(Heading),
    Rule,
    Code(String),
    /// The TeX source of a formula.
    Math(String),
    Diagram(Diagram),
    Quote(Vec<Block>),
    Callout(Callout),
    List(List),
    Table(Table),
}

/// Something that a code block describes and that shows as a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagram {
    pub kind: DiagramKind,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramKind {
    Mermaid,
    /// A drawing of the board, whose source nobody reads.
    Drawing,
}

impl DiagramKind {
    pub fn of(language: &str) -> Option<Self> {
        match language {
            _ if drawing::is_drawing(language) => Some(Self::Drawing),
            _ if language.eq_ignore_ascii_case(mermaid::LANGUAGE) => Some(Self::Mermaid),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub level: u8,
    /// Unique in the page. [`Target::Heading`] refers to it.
    pub id: String,
    pub content: Vec<Inline>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Callout {
    /// The type whose look it takes, one of those of [`markdown::callout_family`].
    pub family: &'static str,
    /// Used in place of those of the family.
    pub color: Option<Color>,
    pub background_color: Option<Color>,
    pub title: Vec<Inline>,
    pub children: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// The first number, for a list that has numbers.
    pub start: Option<u32>,
    pub is_tight: bool,
    pub items: Vec<ListItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    /// Set for a task.
    pub is_done: Option<bool>,
    pub children: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    pub header: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Break,
    Code(String),
    /// The TeX source of a formula.
    Math(String),
    Styled(Style, Vec<Inline>),
    /// With the look that a plugin gives it.
    Looked(TextLook, Vec<Inline>),
    Link(Target, Vec<Inline>),
    Picture(Picture),
    /// The name of something that is not in the page: an embedded note, or a file that cannot be
    /// shown.
    Embed(String),
    Footnote {
        /// The place in [`Page::footnotes`].
        index: usize,
        is_first: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Emphasis,
    Strong,
    Strikethrough,
    Highlight,
    Underline,
    Subscript,
    Superscript,
    Key,
    Small,
    Tag,
    /// A link to a note, which leads nowhere outside the vault.
    NoteLink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Of the web or of mail, nothing else.
    Address(String),
    /// The id of a heading in the page.
    Heading(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub format: PictureFormat,
    pub bytes: Vec<u8>,
    pub alt: String,
    /// The width, and the height when the note gives one.
    pub size: Option<(u32, Option<u32>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    Avif,
    Bmp,
    Gif,
    Jpeg,
    Png,
    Svg,
    Webp,
}

impl PictureFormat {
    /// Tells the format by the content, because a name can say anything.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(Self::Gif),
            [b'B', b'M', ..] => Some(Self::Bmp),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', _, ..] => Some(Self::Avif),
            _ => {
                let text = std::str::from_utf8(bytes).ok()?;
                let text = text.trim_start_matches('\u{feff}').trim_start();
                let is_svg = text.starts_with("<svg")
                    || (text.starts_with("<?xml") || text.starts_with("<!"))
                        && text.contains("<svg");
                is_svg.then_some(Self::Svg)
            }
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Avif => "image/avif",
            Self::Bmp => "image/bmp",
            Self::Gif => "image/gif",
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Svg => "image/svg+xml",
            Self::Webp => "image/webp",
        }
    }
}

impl Page {
    pub fn first_table(&self) -> Option<&Table> {
        self.blocks.iter().find_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
    }
}

/// The words of some content without its looks.
pub fn plain_text(content: &[Inline]) -> String {
    let mut text = String::new();
    for inline in content {
        match inline {
            Inline::Text(part)
            | Inline::Code(part)
            | Inline::Math(part)
            | Inline::Embed(part)
            | Inline::Picture(Picture { alt: part, .. }) => text.push_str(part),
            Inline::Break => text.push('\n'),
            Inline::Styled(_, content) | Inline::Looked(_, content) | Inline::Link(_, content) => {
                text.push_str(&plain_text(content));
            }
            Inline::Footnote { .. } => {}
        }
    }
    text
}
