use memchr::{memchr, memmem};

/// Remembers which terminators are missing from the rest of a text, so that repeated openers
/// cannot rescan it.
#[derive(Default)]
pub(crate) struct MissingTerminators {
    comment: bool,
    instruction: bool,
    declaration: bool,
    character_data: bool,
}

/// Returns the end of the raw HTML that starts at `at`.
pub(crate) fn scan_inline(
    text: &str,
    at: usize,
    missing: &mut MissingTerminators,
) -> Option<usize> {
    let rest = &text[at..];
    let find = |missing: &mut bool, skip: usize, terminator: &str| {
        if *missing {
            return None;
        }
        let tail = rest.as_bytes().get(skip..)?;
        let found = memmem::find(tail, terminator.as_bytes());
        *missing = found.is_none();
        found.map(|index| at + skip + index + terminator.len())
    };
    if let Some(body) = rest.strip_prefix("<!--") {
        if body.starts_with('>') {
            return Some(at + 5);
        }
        if body.starts_with("->") {
            return Some(at + 6);
        }
        return find(&mut missing.comment, 4, "-->");
    }
    if rest.starts_with("<?") {
        return find(&mut missing.instruction, 2, "?>");
    }
    if rest.starts_with("<![CDATA[") {
        return find(&mut missing.character_data, 9, "]]>");
    }
    if rest.starts_with("<!") {
        return rest
            .as_bytes()
            .get(2)
            .filter(|byte| byte.is_ascii_alphabetic())
            .and_then(|_| find(&mut missing.declaration, 2, ">"));
    }
    scan_tag(text, at)
}

pub(crate) fn scan_tag(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let byte = |index: usize| bytes.get(index).copied();
    let skip_space = |mut index: usize| {
        while byte(index).is_some_and(|b| b.is_ascii_whitespace()) {
            index += 1;
        }
        index
    };
    let scan_name = |index: usize| {
        byte(index).filter(u8::is_ascii_alphabetic)?;
        let mut end = index + 1;
        while byte(end).is_some_and(|b| b.is_ascii_alphanumeric() || b == b'-') {
            end += 1;
        }
        Some(end)
    };
    if byte(at + 1) == Some(b'/') {
        let end = skip_space(scan_name(at + 2)?);
        return (byte(end) == Some(b'>')).then_some(end + 1);
    }
    let mut index = scan_name(at + 1)?;
    loop {
        let next = skip_space(index);
        match byte(next)? {
            b'>' => return Some(next + 1),
            b'/' => return (byte(next + 1) == Some(b'>')).then_some(next + 2),
            b if next > index && (b.is_ascii_alphabetic() || matches!(b, b'_' | b':')) => {}
            _ => return None,
        }
        index = next + 1;
        while byte(index)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
        {
            index += 1;
        }
        let equals = skip_space(index);
        if byte(equals) != Some(b'=') {
            continue;
        }
        let value = skip_space(equals + 1);
        index = match byte(value)? {
            quote @ (b'"' | b'\'') => value + 2 + memchr(quote, &bytes[value + 1..])?,
            _ => {
                let mut end = value;
                while byte(end).is_some_and(|b| {
                    !b.is_ascii_whitespace()
                        && !matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                }) {
                    end += 1;
                }
                if end == value {
                    return None;
                }
                end
            }
        };
    }
}

/// What ends an HTML block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockEnd {
    RawText,
    Terminator(&'static str),
    BlankLine,
}

const RAW_TEXT_TAGS: [&str; 4] = ["script", "pre", "style", "textarea"];

const BLOCK_TAGS: [&str; 62] = [
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

impl BlockEnd {
    /// Classifies the HTML block that a line starts, or returns `None` when it starts none.
    pub(crate) fn of_start(line: &str, interrupts_paragraph: bool) -> Option<Self> {
        let body = line.strip_prefix('<')?;
        if body.starts_with("!--") {
            return Some(Self::Terminator("-->"));
        }
        if body.starts_with('?') {
            return Some(Self::Terminator("?>"));
        }
        if body.starts_with("![CDATA[") {
            return Some(Self::Terminator("]]>"));
        }
        if let Some(declaration) = body.strip_prefix('!') {
            return declaration
                .starts_with(|c: char| c.is_ascii_alphabetic())
                .then_some(Self::Terminator(">"));
        }
        let name_start = body.strip_prefix('/').unwrap_or(body);
        let len = name_start
            .bytes()
            .take_while(u8::is_ascii_alphanumeric)
            .count();
        let (name, rest) = name_start.split_at(len);
        let delimited =
            rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>');
        let is_one_of = |names: &[&str]| names.iter().any(|tag| name.eq_ignore_ascii_case(tag));
        if delimited && !body.starts_with('/') && is_one_of(&RAW_TEXT_TAGS) {
            return Some(Self::RawText);
        }
        if (delimited || rest.starts_with("/>")) && is_one_of(&BLOCK_TAGS) {
            return Some(Self::BlankLine);
        }
        if interrupts_paragraph {
            return None;
        }
        let end = scan_tag(line, 0)?;
        line[end..].trim().is_empty().then_some(Self::BlankLine)
    }

    pub(crate) fn ends_with(self, line: &str) -> bool {
        match self {
            Self::Terminator(terminator) => line.contains(terminator),
            Self::BlankLine => false,
            Self::RawText => memmem::find_iter(line.as_bytes(), b"</").any(|at| {
                let rest = &line.as_bytes()[at + 2..];
                RAW_TEXT_TAGS.iter().any(|tag| {
                    rest.len() > tag.len()
                        && rest[..tag.len()].eq_ignore_ascii_case(tag.as_bytes())
                        && rest[tag.len()] == b'>'
                })
            }),
        }
    }
}
