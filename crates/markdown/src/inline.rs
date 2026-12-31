use smallvec::SmallVec;

use crate::Span;

/// Source ranges of content that may continue over several lines. Each range covers one line, so
/// the container markers between lines are never part of the content.
pub type Segments = SmallVec<[Span; 1]>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inline {
    pub span: Span,
    pub kind: InlineKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineKind {
    Text,
    /// A backslash followed by the character it escapes.
    Escape,
    /// An HTML character reference such as `&amp;`.
    Entity,
    SoftBreak,
    HardBreak,
    Code(Box<Verbatim>),
    Math(Box<Verbatim>),
    Comment(Box<Verbatim>),
    Emphasis(Box<Styled>),
    Strong(Box<Styled>),
    Strikethrough(Box<Styled>),
    Highlight(Box<Styled>),
    Link(Box<Link>),
    Image(Box<Link>),
    Autolink(Box<Autolink>),
    WikiLink(Box<WikiLink>),
    /// `#tag`. The marker is the first byte.
    Tag,
    FootnoteReference {
        label: Span,
    },
    /// `^[text]`.
    InlineFootnote(Box<Styled>),
    Html,
    /// `^id` at the end of a block, with the blanks before it.
    BlockId {
        id: Span,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verbatim {
    pub opening: Span,
    pub content: Segments,
    pub closing: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Styled {
    pub opening: Span,
    pub children: Vec<Inline>,
    pub closing: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub opening: Span,
    pub children: Vec<Inline>,
    /// Everything after the text: `](destination "title")`, `][label]` or `]`.
    pub closing: Span,
    pub target: LinkTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Inline {
        destination: Span,
        title: Option<Span>,
    },
    /// The label of a [`LinkDefinition`](crate::LinkDefinition). Look it up with
    /// [`Document::definition`](crate::Document::definition).
    Reference { label: Span },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autolink {
    pub kind: AutolinkKind,
    pub destination: Span,
    /// `<` and `>`, absent for a bare URL.
    pub brackets: Option<(Span, Span)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutolinkKind {
    Uri,
    Email,
    /// `www.` without a scheme.
    Www,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiLink {
    pub kind: WikiLinkKind,
    pub opening: Span,
    /// The note name or path. Empty when the link points into its own note.
    pub target: Span,
    pub subpath: Option<Subpath>,
    pub alias: Option<Span>,
    pub closing: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WikiLinkKind {
    Link,
    /// `![[target]]`.
    Embed,
    /// `@[[person]]`.
    Mention,
}

/// The part of a wikilink after `#`, without its marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subpath {
    Heading(Span),
    Block(Span),
}

impl InlineKind {
    pub fn children(&self) -> &[Inline] {
        match self {
            Self::Emphasis(styled)
            | Self::Strong(styled)
            | Self::Strikethrough(styled)
            | Self::Highlight(styled)
            | Self::InlineFootnote(styled) => &styled.children,
            Self::Link(link) | Self::Image(link) => &link.children,
            _ => &[],
        }
    }
}

impl Inline {
    /// Visits every syntax marker under this span in source order of the owning element.
    pub fn visit_markers(&self, visit: &mut impl FnMut(Marker)) {
        let mut mark = |span: Span| {
            if !span.is_empty() {
                visit(Marker {
                    owner: self.span,
                    span,
                });
            }
        };
        match &self.kind {
            InlineKind::Escape | InlineKind::Tag => {
                let start = self.span.start();
                mark(Span::new(start, start + 1));
            }
            InlineKind::Code(verbatim)
            | InlineKind::Math(verbatim)
            | InlineKind::Comment(verbatim) => {
                mark(verbatim.opening);
                mark(verbatim.closing);
            }
            InlineKind::Emphasis(styled)
            | InlineKind::Strong(styled)
            | InlineKind::Strikethrough(styled)
            | InlineKind::Highlight(styled)
            | InlineKind::InlineFootnote(styled) => {
                mark(styled.opening);
                mark(styled.closing);
            }
            InlineKind::Link(link) | InlineKind::Image(link) => {
                mark(link.opening);
                mark(link.closing);
            }
            InlineKind::Autolink(link) => {
                if let Some((opening, closing)) = link.brackets {
                    mark(opening);
                    mark(closing);
                }
            }
            InlineKind::WikiLink(link) => {
                mark(link.opening);
                mark(link.closing);
            }
            InlineKind::BlockId { .. } => mark(self.span),
            InlineKind::Text
            | InlineKind::Entity
            | InlineKind::SoftBreak
            | InlineKind::HardBreak
            | InlineKind::FootnoteReference { .. }
            | InlineKind::Html => {}
        }
        for child in self.kind.children() {
            child.visit_markers(visit);
        }
    }
}

/// A run of syntax characters and the element it belongs to. A preview hides `span` while the
/// cursor is outside `owner`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    pub owner: Span,
    pub span: Span,
}
