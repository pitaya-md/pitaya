use markdown::{
    AutolinkKind, Block, Document, Inline, InlineKind, Piece, Span, WikiLinkKind, is_image,
};

/// The reader asked to open a link. Whoever shows the note decides what that means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLink {
    pub target: LinkTarget,
    pub in_new_tab: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// An address, or the path of a file or a note, as in `[text](destination)`.
    Destination(String),
    /// `[[name#subpath]]`. The name is empty when the link points into its own note.
    Note {
        name: String,
        subpath: Option<Subpath>,
    },
    /// The name of a tag, without `#`.
    Tag(String),
    Footnote {
        label: String,
        /// Where its definition starts in the note.
        definition: Option<usize>,
    },
}

impl LinkTarget {
    pub(crate) fn is_web(&self) -> bool {
        let Self::Destination(address) = self else {
            return false;
        };
        let scheme = address.split_once("://").map(|(scheme, _)| scheme);
        scheme.is_some_and(|scheme| {
            ["http", "https"]
                .iter()
                .any(|web| scheme.eq_ignore_ascii_case(web))
        })
    }

    /// Whether it leads to a note or another file of the vault.
    pub fn is_in_vault(&self) -> bool {
        match self {
            Self::Note { .. } => true,
            Self::Destination(address) => {
                !address.starts_with("//") && address_scheme(address).is_none()
            }
            Self::Tag(_) | Self::Footnote { .. } => false,
        }
    }
}

/// The part of an address before the colon. One letter is the drive of a Windows path.
pub fn address_scheme(address: &str) -> Option<&str> {
    let (scheme, _) = address.split_once(':')?;
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '+' | '.' | '-'));
    is_scheme.then_some(scheme)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subpath {
    Heading(String),
    Block(String),
}

/// A text that is a link and nothing else, such as a value of a property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WholeLink {
    pub label: String,
    pub target: LinkTarget,
}

impl WholeLink {
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let document = Document::parse(text).ok()?;
        let (piece, link) = link_at(text, &document, 0)?;
        if piece.resolve(link.span) != (0..text.len()) {
            return None;
        }
        let label = match &link.kind {
            InlineKind::WikiLink(link) => {
                let shown = piece.resolve(link.opening).end..piece.resolve(link.closing).start;
                link.alias.map_or(shown, |alias| piece.resolve(alias))
            }
            InlineKind::Link(link) => {
                piece.resolve(link.opening).end..piece.resolve(link.closing).start
            }
            InlineKind::Autolink(link) => piece.resolve(link.destination),
            _ => return None,
        };
        Some(Self {
            label: text[label].trim().to_owned(),
            target: target_of(text, &document, piece, link)?,
        })
    }
}

/// What the link at `offset` leads to.
pub(crate) fn target_at(source: &str, document: &Document, offset: usize) -> Option<LinkTarget> {
    let (piece, link) = link_at(source, document, offset)?;
    target_of(source, document, piece, link)
}

pub(crate) fn target_of(
    source: &str,
    document: &Document,
    piece: Piece,
    link: &Inline,
) -> Option<LinkTarget> {
    let text = |span: Span| &source[piece.resolve(span)];
    match &link.kind {
        InlineKind::Link(link) => match link.target {
            markdown::LinkTarget::Inline {
                destination: span, ..
            } => Some(LinkTarget::Destination(
                markdown::unescape(text(span)).into_owned(),
            )),
            markdown::LinkTarget::Reference { label } => {
                let destination = document.destination(text(label))?;
                Some(LinkTarget::Destination(destination.to_owned()))
            }
        },
        InlineKind::Autolink(link) => {
            let address = text(link.destination);
            Some(LinkTarget::Destination(match link.kind {
                AutolinkKind::Uri => address.to_owned(),
                AutolinkKind::Email => format!("mailto:{address}"),
                AutolinkKind::Www => format!("https://{address}"),
            }))
        }
        InlineKind::WikiLink(link) => Some(LinkTarget::Note {
            name: text(link.target).to_owned(),
            subpath: link.subpath.map(|subpath| match subpath {
                markdown::Subpath::Heading(span) => Subpath::Heading(text(span).to_owned()),
                markdown::Subpath::Block(span) => Subpath::Block(text(span).to_owned()),
            }),
        }),
        InlineKind::Tag => Some(LinkTarget::Tag(text(link.span)[1..].to_owned())),
        InlineKind::FootnoteReference { label } => {
            let label = text(*label);
            let footnote = document.footnote(label);
            Some(LinkTarget::Footnote {
                label: label.to_owned(),
                definition: footnote
                    .map(|(section, footnote)| section.resolve(footnote.marker).start),
            })
        }
        _ => None,
    }
}

/// The link that the character at `offset` is a part of.
pub(crate) fn link_at<'a>(
    source: &str,
    document: &'a Document,
    offset: usize,
) -> Option<(Piece<'a>, &'a Inline)> {
    let end = offset + 1;
    document.pieces_in(offset..end).find_map(|piece| {
        let mut blocks = piece.blocks().iter();
        blocks.find_map(|block| link_in_block(source, piece, block, offset))
    })
}

fn link_in_block<'a>(
    source: &str,
    piece: Piece<'a>,
    block: &'a Block,
    offset: usize,
) -> Option<(Piece<'a>, &'a Inline)> {
    if !piece.resolve(block.span).contains(&offset) {
        return None;
    }
    block
        .inlines()
        .find_map(|inline| link_in(source, piece, inline, offset))
        .map(|link| (piece, link))
        .or_else(|| {
            piece
                .children(block)
                .find_map(|child| link_in_block(source, piece, child, offset))
        })
}

fn link_in<'a>(
    source: &str,
    piece: Piece,
    inline: &'a Inline,
    offset: usize,
) -> Option<&'a Inline> {
    if !piece.resolve(inline.span).contains(&offset) {
        return None;
    }
    let is_link = match &inline.kind {
        InlineKind::Link(_)
        | InlineKind::Autolink(_)
        | InlineKind::Tag
        | InlineKind::FootnoteReference { .. } => true,
        InlineKind::WikiLink(link) => {
            let is_embed = link.kind == WikiLinkKind::Embed;
            !(is_embed && is_image(&source[piece.resolve(link.target)]))
        }
        _ => false,
    };
    if is_link {
        return Some(inline);
    }
    let mut children = inline.kind.children().iter();
    children.find_map(|child| link_in(source, piece, child, offset))
}
