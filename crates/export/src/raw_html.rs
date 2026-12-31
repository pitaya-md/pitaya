use crate::page::{Block, Inline, Style};

/// The only tags whose look a page keeps. None keeps its attributes.
const STYLES: &[(&str, Style)] = &[
    ("b", Style::Strong),
    ("strong", Style::Strong),
    ("i", Style::Emphasis),
    ("em", Style::Emphasis),
    ("s", Style::Strikethrough),
    ("del", Style::Strikethrough),
    ("strike", Style::Strikethrough),
    ("mark", Style::Highlight),
    ("u", Style::Underline),
    ("ins", Style::Underline),
    ("sub", Style::Subscript),
    ("sup", Style::Superscript),
    ("kbd", Style::Key),
    ("small", Style::Small),
];

/// Elements whose content is no text for a reader.
const DROPPED: &[&str] = &["script", "style", "template", "noscript", "iframe", "title"];

/// Tags that stand in a line of text and so do not end a paragraph.
const IN_LINE: &[&str] = &[
    "a", "abbr", "br", "cite", "code", "font", "q", "span", "time",
];

enum Token<'a> {
    Text(&'a str),
    Tag {
        name: &'a str,
        is_closing: bool,
    },
    /// A comment or a declaration.
    Hidden,
}

/// Reads one token at the start of `html`, which is not empty. A `<` that starts no tag is text.
fn token(html: &str) -> (Token<'_>, &str) {
    let Some(tag) = html.strip_prefix('<') else {
        let (text, rest) = html.split_at(html.find('<').unwrap_or(html.len()));
        return (Token::Text(text), rest);
    };
    if tag.starts_with(['!', '?']) {
        let end = if tag.starts_with("!--") { "-->" } else { ">" };
        let rest = tag.split_once(end).map_or("", |(_, rest)| rest);
        return (Token::Hidden, rest);
    }
    let (is_closing, tag) = match tag.strip_prefix('/') {
        Some(tag) => (true, tag),
        None => (false, tag),
    };
    let named = tag.starts_with(|start: char| start.is_ascii_alphabetic());
    let name_end = tag.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'));
    let name = &tag[..name_end.unwrap_or(tag.len())];
    match tag_end(tag).filter(|_| named) {
        Some(end) => (Token::Tag { name, is_closing }, &tag[end..]),
        None => {
            let next = html[1..].find('<').map_or(html.len(), |at| at + 1);
            let (text, rest) = html.split_at(next);
            (Token::Text(text), rest)
        }
    }
}

/// Where a tag ends, past the `>` that is in none of its quoted values.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    tag.char_indices().find_map(|(at, character)| {
        match (quote, character) {
            (Some(open), _) if open == character => quote = None,
            (None, '"' | '\'') => quote = Some(character),
            (None, '>') => return Some(at + 1),
            _ => {}
        }
        None
    })
}

fn known(names: &[&'static str], name: &str) -> Option<&'static str> {
    let mut names = names.iter();
    names.find(|it| it.eq_ignore_ascii_case(name)).copied()
}

/// The element that this tag opens, when nothing of it belongs in a page.
pub(crate) fn opens_dropped(tag: &str) -> Option<&'static str> {
    match token(tag).0 {
        Token::Tag {
            name,
            is_closing: false,
        } => known(DROPPED, name),
        _ => None,
    }
}

pub(crate) fn closes(tag: &str, element: &str) -> bool {
    matches!(token(tag).0, Token::Tag { name, is_closing: true } if name.eq_ignore_ascii_case(element))
}

/// Inline content under construction. Tags that nothing closes end with it, so that what comes out
/// is always a tree.
#[derive(Default)]
pub(crate) struct Flow {
    done: Vec<Inline>,
    open: Vec<Opened>,
}

struct Opened {
    tag: &'static str,
    style: Style,
    /// What came before the tag.
    before: Vec<Inline>,
}

impl Flow {
    pub(crate) fn push(&mut self, inline: Inline) {
        match (self.done.last_mut(), inline) {
            (Some(Inline::Text(last)), Inline::Text(text)) => last.push_str(&text),
            (_, inline) => self.done.push(inline),
        }
    }

    /// Takes over a tag between Markdown.
    pub(crate) fn tag(&mut self, tag: &str) {
        if let Token::Tag { name, is_closing } = token(tag).0 {
            self.named_tag(name, is_closing);
        }
    }

    fn named_tag(&mut self, name: &str, is_closing: bool) {
        if name.eq_ignore_ascii_case("br") {
            return self.push(Inline::Break);
        }
        let mut styles = STYLES.iter();
        let Some(&(tag, style)) = styles.find(|(tag, _)| tag.eq_ignore_ascii_case(name)) else {
            return;
        };
        if !is_closing {
            let before = std::mem::take(&mut self.done);
            self.open.push(Opened { tag, style, before });
        } else if let Some(depth) = self.open.iter().rposition(|opened| opened.tag == tag) {
            self.close_to(depth);
        }
    }

    fn close_to(&mut self, depth: usize) {
        while self.open.len() > depth
            && let Some(opened) = self.open.pop()
        {
            let content = std::mem::replace(&mut self.done, opened.before);
            if !content.is_empty() {
                self.done.push(Inline::Styled(opened.style, content));
            }
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Inline> {
        self.close_to(0);
        self.done
    }
}

/// The text of a block of raw HTML as paragraphs.
pub(crate) fn paragraphs(html: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut flow = Flow::default();
    let mut end_paragraph = |flow: &mut Flow| {
        let content = std::mem::take(flow).finish();
        let is_blank = |inline: &Inline| match inline {
            Inline::Text(text) => text.trim().is_empty(),
            inline => *inline == Inline::Break,
        };
        if !content.iter().all(is_blank) {
            blocks.push(Block::Paragraph(content));
        }
    };
    let mut rest = html;
    while !rest.is_empty() {
        let (token, after) = token(rest);
        rest = after;
        match token {
            Token::Text(text) => flow.push(Inline::Text(words(text))),
            Token::Hidden => {}
            Token::Tag { name, is_closing } => {
                if let Some(element) = known(DROPPED, name).filter(|_| !is_closing) {
                    rest = after_element(rest, element);
                    continue;
                }
                let is_style = STYLES.iter().any(|(tag, _)| tag.eq_ignore_ascii_case(name));
                if !is_style && known(IN_LINE, name).is_none() {
                    end_paragraph(&mut flow);
                }
                flow.named_tag(name, is_closing);
            }
        }
    }
    end_paragraph(&mut flow);
    blocks
}

/// Skips the content of an element and its closing tag, or nothing when it has none.
fn after_element<'a>(html: &'a str, element: &str) -> &'a str {
    let mut closings = html.match_indices("</").map(|(at, _)| &html[at..]);
    let closing = closings.find(|rest| closes(rest, element));
    closing.map_or(html, |closing| token(closing).1)
}

/// The text with its references decoded, and with one space for blanks and line breaks as in HTML.
fn words(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len());
    for character in text.chars() {
        match character.is_ascii_whitespace() {
            true if spaced.ends_with(' ') => {}
            true => spaced.push(' '),
            false => spaced.push(character),
        }
    }
    html_escape::decode_html_entities(&spaced).into_owned()
}
