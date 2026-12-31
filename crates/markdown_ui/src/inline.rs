use crate::{
    open_link::{self, target_of},
    style::Mark,
};
use markdown::{Document, Inline, InlineKind, LinkTarget, Piece, Span, Styled, Subpath, Verbatim};
use markdown::{WikiLink, WikiLinkKind, is_image, split_size};
use std::ops::Range;

/// How a range of the source looks in a preview.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InlinePart {
    Mark(Range<usize>, Mark),
    /// A link to another note or file, or to the web.
    Link(Range<usize>, open_link::LinkTarget),
    /// Where a link ends that leaves the vault.
    ExternalLink(usize),
    /// Syntax that a preview leaves out. An editor shows it while a selection touches `scope`.
    Syntax {
        range: Range<usize>,
        scope: Range<usize>,
    },
    /// An element that a preview shows instead of the source.
    Element {
        range: Range<usize>,
        element: InlineElement,
        /// Whether the element leads somewhere.
        is_link: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InlineElement {
    Image(ImageReference),
    /// A link to a note that is shown in place.
    Note(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImageReference {
    pub destination: String,
    pub alt: String,
    /// The width and the height after `|`, as in `|300` and `|300x200`.
    pub size: Option<(u32, Option<u32>)>,
}

/// Lists the parts of inline Markdown, outer ones first.
pub(crate) fn visit_inlines(
    source: &str,
    document: &Document,
    piece: Piece,
    inlines: &[Inline],
    visit: &mut impl FnMut(InlinePart),
) {
    let mut visitor = Visitor {
        source,
        document,
        piece,
        is_in_link: false,
        visit,
    };
    visitor.siblings(inlines, None);
}

/// What an element of HTML inside a text looks like.
fn html_mark(name: &str) -> Option<Mark> {
    let name = name.to_ascii_lowercase();
    Some(match name.as_str() {
        "kbd" => Mark::Key,
        "u" => Mark::Underline,
        "sub" => Mark::Subscript,
        "sup" => Mark::Superscript,
        "mark" => Mark::Highlight,
        _ => return None,
    })
}

struct Visitor<'a, F> {
    source: &'a str,
    document: &'a Document,
    piece: Piece<'a>,
    is_in_link: bool,
    visit: &'a mut F,
}

impl<F: FnMut(InlinePart)> Visitor<'_, F> {
    fn mark(&mut self, range: Range<usize>, mark: Mark) {
        if !range.is_empty() {
            (self.visit)(InlinePart::Mark(range, mark));
        }
    }

    fn link(&mut self, range: Range<usize>, link: &Inline) {
        self.mark(range.clone(), Mark::Link);
        if let Some(target) = target_of(self.source, self.document, self.piece, link) {
            let is_picture = matches!(&link.kind, InlineKind::Link(link)
                if link.children.iter().any(|child| matches!(child.kind, InlineKind::Image(_))));
            let is_external = !is_picture && target.is_web();
            let end = range.end;
            (self.visit)(InlinePart::Link(range, target));
            if is_external {
                (self.visit)(InlinePart::ExternalLink(end));
            }
        }
    }

    fn siblings(&mut self, inlines: &[Inline], parent: Option<&Range<usize>>) {
        let mut elements = Vec::<(usize, Range<usize>)>::new();
        for (index, inline) in inlines.iter().enumerate() {
            if inline.kind != InlineKind::Html {
                self.inline(inline, parent);
                continue;
            }
            let range = self.piece.resolve(inline.span);
            if let Some(position) = elements.iter().position(|(closing, _)| *closing == index) {
                let (_, scope) = elements.swap_remove(position);
                self.syntax(range, &scope);
            } else if let Some((mark, closing)) = self.html_element(&inlines[index..]) {
                let scope = range.start..self.piece.resolve(inlines[index + closing].span).end;
                self.mark(scope.clone(), mark);
                self.syntax(range, &scope);
                elements.push((index + closing, scope));
            } else {
                self.mark(range, Mark::Syntax);
            }
        }
    }

    /// The look of the element that the first of `inlines` opens, and which of them closes it.
    fn html_element(&self, inlines: &[Inline]) -> Option<(Mark, usize)> {
        let name = self.text(inlines[0].span);
        let name = name.strip_prefix('<')?.strip_suffix('>')?;
        let mark = html_mark(name)?;
        let closing = inlines.iter().position(|inline| {
            let closed = self.text(inline.span).strip_prefix("</");
            let closed = closed.and_then(|closed| closed.strip_suffix('>'));
            inline.kind == InlineKind::Html
                && closed.is_some_and(|closed| closed.eq_ignore_ascii_case(name))
        });
        Some((mark, closing?))
    }

    fn syntax(&mut self, range: Range<usize>, scope: &Range<usize>) {
        if !range.is_empty() {
            self.mark(range.clone(), Mark::Syntax);
            (self.visit)(InlinePart::Syntax {
                range,
                scope: scope.clone(),
            });
        }
    }

    fn element(&mut self, range: Range<usize>, element: InlineElement) {
        let is_link = self.is_in_link || matches!(element, InlineElement::Note(_));
        (self.visit)(InlinePart::Element {
            range,
            element,
            is_link,
        });
    }

    fn text(&self, span: Span) -> &str {
        &self.source[self.piece.resolve(span)]
    }

    /// `parent` is the scope of an element that has nothing but this one inside its markers. The
    /// two show their markers together.
    fn inline(&mut self, inline: &Inline, parent: Option<&Range<usize>>) {
        let range = self.piece.resolve(inline.span);
        let scope = parent.unwrap_or(&range).clone();
        match &inline.kind {
            InlineKind::Text | InlineKind::Entity | InlineKind::SoftBreak => {}
            InlineKind::Escape => {
                self.syntax(range.start..range.start + 1, &scope);
            }
            InlineKind::HardBreak => {
                if self.source[range.clone()].starts_with('\\') {
                    self.syntax(
                        range.start..range.start + 1,
                        &(range.start..range.start + 1),
                    );
                }
            }
            InlineKind::Code(code) => self.verbatim(code, Mark::InlineCode, range, &scope),
            InlineKind::Math(math) => self.verbatim(math, Mark::InlineMath, range, &scope),
            InlineKind::Comment(_) => self.mark(range, Mark::Comment),
            InlineKind::Html | InlineKind::BlockId { .. } => {
                self.mark(range, Mark::Syntax);
            }
            InlineKind::Emphasis(styled) => self.styled(styled, Mark::Emphasis, range, &scope),
            InlineKind::Strong(styled) => self.styled(styled, Mark::Strong, range, &scope),
            InlineKind::Strikethrough(styled) => {
                self.styled(styled, Mark::Strikethrough, range, &scope);
            }
            InlineKind::Highlight(styled) => self.styled(styled, Mark::Highlight, range, &scope),
            InlineKind::Link(link) => {
                self.link(range, inline);
                self.is_in_link = true;
                self.children(link.opening, &link.children, link.closing, &scope);
                self.is_in_link = false;
            }
            InlineKind::Image(link) => {
                let destination = match link.target {
                    LinkTarget::Inline { destination, .. } => {
                        markdown::unescape(self.text(destination)).into_owned()
                    }
                    LinkTarget::Reference { label } => {
                        let destination = self.document.destination(self.text(label));
                        destination.unwrap_or_default().to_owned()
                    }
                };
                let label =
                    self.piece.resolve(link.opening).end..self.piece.resolve(link.closing).start;
                let (alt, size) = split_size(&self.source[label]);
                let image = ImageReference {
                    destination,
                    alt: alt.to_owned(),
                    size,
                };
                self.mark(range.clone(), Mark::Syntax);
                self.element(range, InlineElement::Image(image));
            }
            InlineKind::Autolink(link) => {
                self.mark(range.clone(), Mark::Link);
                let target = target_of(self.source, self.document, self.piece, inline);
                if target.is_some_and(|target| target.is_web()) {
                    (self.visit)(InlinePart::ExternalLink(range.end));
                }
                if let Some((opening, closing)) = link.brackets {
                    self.syntax(self.piece.resolve(opening), &scope);
                    self.syntax(self.piece.resolve(closing), &scope);
                }
            }
            InlineKind::WikiLink(link) => self.wiki_link(inline, link, range, &scope),
            InlineKind::Tag => {
                self.mark(range, Mark::Tag);
            }
            InlineKind::FootnoteReference { label } => {
                let label = self.piece.resolve(*label);
                self.mark(range.clone(), Mark::Footnote);
                self.syntax(range.start..label.start, &scope);
                self.syntax(label.end..range.end, &scope);
            }
            InlineKind::InlineFootnote(styled) => {
                self.mark(range, Mark::Footnote);
                self.siblings(&styled.children, None);
            }
        }
    }

    fn verbatim(&mut self, text: &Verbatim, mark: Mark, range: Range<usize>, scope: &Range<usize>) {
        self.mark(range, mark);
        self.syntax(self.piece.resolve(text.opening), scope);
        self.syntax(self.piece.resolve(text.closing), scope);
    }

    fn styled(&mut self, styled: &Styled, mark: Mark, range: Range<usize>, scope: &Range<usize>) {
        self.mark(range, mark);
        self.children(styled.opening, &styled.children, styled.closing, scope);
    }

    fn children(
        &mut self,
        opening: Span,
        children: &[Inline],
        closing: Span,
        scope: &Range<usize>,
    ) {
        self.syntax(self.piece.resolve(opening), scope);
        let shared = (children.len() == 1).then_some(scope);
        self.siblings(children, shared);
        self.syntax(self.piece.resolve(closing), scope);
    }

    fn wiki_link(
        &mut self,
        inline: &Inline,
        link: &WikiLink,
        range: Range<usize>,
        scope: &Range<usize>,
    ) {
        let target = self.piece.resolve(link.target);
        let subpath = link.subpath.map(|subpath| match subpath {
            Subpath::Heading(span) | Subpath::Block(span) => self.piece.resolve(span),
        });
        let destination = target.start..subpath.map_or(target.end, |subpath| subpath.end);
        if link.kind == WikiLinkKind::Embed {
            let alias = link.alias.map_or("", |alias| self.text(alias));
            let (alt, size) = split_size(alias);
            let element = if is_image(&self.source[target.clone()]) {
                InlineElement::Image(ImageReference {
                    destination: self.source[target].to_owned(),
                    alt: alt.to_owned(),
                    size,
                })
            } else {
                InlineElement::Note(match alias {
                    "" => self.source[destination].to_owned(),
                    alias => alias.to_owned(),
                })
            };
            self.mark(range.clone(), Mark::Syntax);
            self.element(range, element);
            return;
        }
        let shown = link
            .alias
            .map(|alias| self.piece.resolve(alias))
            .filter(|alias| !alias.is_empty())
            .unwrap_or(destination);
        let mut opening = range.start..shown.start;
        if link.kind == WikiLinkKind::Mention {
            opening.start += 1;
            self.mark(range.clone(), Mark::Mention);
        } else {
            self.link(range.clone(), inline);
        }
        self.syntax(opening, scope);
        self.syntax(shown.end..range.end, scope);
    }
}
