use std::{borrow::Cow, ops::Range};

use rustc_hash::FxHashMap;

const MAX_LABEL_LEN: usize = 999;
const MAX_DESTINATION_PARENS: usize = 32;

/// A link or footnote definition, as the rest of the document sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Definition {
    pub(crate) key: Box<str>,
    /// Where a link definition leads, with its escapes resolved.
    pub(crate) destination: Option<Box<str>>,
}

/// The labels that are defined, each with the destination of its first definition.
pub(crate) type Labels = FxHashMap<Box<str>, Option<Box<str>>>;

pub(crate) fn label_key(label: &str) -> Box<str> {
    let mut key = String::with_capacity(label.len());
    for word in label.split_whitespace() {
        if !key.is_empty() {
            key.push(' ');
        }
        if word.is_ascii() {
            key.extend(word.chars().map(|c| c.to_ascii_uppercase()));
        } else {
            key.push_str(&word.to_lowercase().to_uppercase());
        }
    }
    key.into()
}

/// A key that no link label has, because those have no line breaks.
pub(crate) fn footnote_key(label: &str) -> Box<str> {
    format!("\n{}", label_key(label)).into()
}

/// Resolves the backslash escapes and character references of a destination, title or info string.
pub fn unescape(text: &str) -> Cow<'_, str> {
    if memchr::memchr2(b'\\', b'&', text.as_bytes()).is_none() {
        return Cow::Borrowed(text);
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = memchr::memchr2(b'\\', b'&', rest.as_bytes()) {
        output.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(escaped) = rest
            .strip_prefix('\\')
            .and_then(|tail| tail.chars().next())
            .filter(char::is_ascii_punctuation)
        {
            output.push(escaped);
            rest = &rest[2..];
        } else if let Some((decoded, len)) = decode_entity(rest) {
            output.push_str(&decoded);
            rest = &rest[len..];
        } else {
            output.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    output.push_str(rest);
    Cow::Owned(output)
}

/// Decodes the character reference at the start of `text` and returns its length.
pub(crate) fn decode_entity(text: &str) -> Option<(Cow<'static, str>, usize)> {
    let body = text.strip_prefix('&')?;
    if let Some(number) = body.strip_prefix('#') {
        let (digits, radix, max_len, prefix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, 6, 3),
            None => (number, 10, 7, 2),
        };
        let len = digits
            .bytes()
            .take_while(|byte| char::from(*byte).is_digit(radix))
            .count();
        if len == 0 || len > max_len || digits.as_bytes().get(len) != Some(&b';') {
            return None;
        }
        let code = u32::from_str_radix(&digits[..len], radix).ok()?;
        let decoded = char::from_u32(code)
            .filter(|c| *c != '\0')
            .unwrap_or(char::REPLACEMENT_CHARACTER);
        return Some((Cow::Owned(decoded.to_string()), prefix + len + 1));
    }
    let len = body
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric())
        .count();
    if len == 0 || body.as_bytes().get(len) != Some(&b';') {
        return None;
    }
    let entity = &text[..len + 2];
    match html_escape::decode_html_entities(entity) {
        Cow::Owned(decoded) if decoded != entity => Some((Cow::Owned(decoded), entity.len())),
        _ => None,
    }
}

pub(crate) struct Scanned {
    pub(crate) inner: Range<usize>,
    pub(crate) end: usize,
}

/// Scans `[label]` with `at` on the opening bracket.
pub(crate) fn scan_label(text: &str, at: usize) -> Option<Scanned> {
    let bytes = text.as_bytes();
    let start = at + 1;
    let mut index = start;
    while let Some(byte) = bytes.get(index) {
        match byte {
            b']' => {
                return Some(Scanned {
                    inner: start..index,
                    end: index + 1,
                });
            }
            b'[' => return None,
            b'\\' if bytes.get(index + 1).is_some_and(u8::is_ascii_punctuation) => index += 1,
            _ => {}
        }
        index += 1;
        if index - start > MAX_LABEL_LEN {
            return None;
        }
    }
    None
}

pub(crate) fn scan_destination(text: &str, at: usize) -> Option<Scanned> {
    let bytes = text.as_bytes();
    if bytes.get(at) == Some(&b'<') {
        let mut index = at + 1;
        while let Some(byte) = bytes.get(index) {
            match byte {
                b'>' => {
                    return Some(Scanned {
                        inner: at + 1..index,
                        end: index + 1,
                    });
                }
                b'<' | b'\n' | b'\r' => return None,
                b'\\' if bytes.get(index + 1).is_some_and(u8::is_ascii_punctuation) => index += 1,
                _ => {}
            }
            index += 1;
        }
        return None;
    }
    let mut depth = 0;
    let mut index = at;
    while let Some(byte) = bytes.get(index) {
        match byte {
            b'(' => {
                depth += 1;
                if depth > MAX_DESTINATION_PARENS {
                    return None;
                }
            }
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b'\\' if bytes.get(index + 1).is_some_and(u8::is_ascii_punctuation) => index += 1,
            b' ' => break,
            byte if byte.is_ascii_control() => break,
            _ => {}
        }
        index += 1;
    }
    (depth == 0).then_some(Scanned {
        inner: at..index,
        end: index,
    })
}

pub(crate) fn scan_title(text: &str, at: usize) -> Option<Scanned> {
    let bytes = text.as_bytes();
    let close = match bytes.get(at)? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut index = at + 1;
    while let Some(byte) = bytes.get(index) {
        match byte {
            byte if *byte == close => {
                return Some(Scanned {
                    inner: at + 1..index,
                    end: index + 1,
                });
            }
            b'(' if close == b')' => return None,
            b'\\' if bytes.get(index + 1).is_some_and(u8::is_ascii_punctuation) => index += 1,
            _ => {}
        }
        index += 1;
    }
    None
}

/// Skips blanks and at most one line ending.
pub(crate) fn skip_blanks_and_newline(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut index = at;
    let mut newline = false;
    while let Some(byte) = bytes.get(index) {
        match byte {
            b' ' | b'\t' | b'\r' => {}
            b'\n' if !newline => newline = true,
            _ => break,
        }
        index += 1;
    }
    index
}

pub(crate) struct DefinitionScan {
    pub(crate) label: Range<usize>,
    pub(crate) destination: Range<usize>,
    pub(crate) title: Option<Range<usize>>,
    /// The end of the content, before the blanks that close the line.
    pub(crate) content_end: usize,
    /// The start of the line after the definition.
    pub(crate) end: usize,
}

/// Scans a link reference definition at the start of a line of paragraph text.
pub(crate) fn scan_definition(text: &str, at: usize) -> Option<DefinitionScan> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let label = scan_label(text, at)?;
    if text[label.inner.clone()].trim().is_empty() || bytes.get(label.end) != Some(&b':') {
        return None;
    }
    let destination_start = skip_blanks_and_newline(text, label.end + 1);
    let destination = scan_destination(text, destination_start)?;
    if destination.end == destination_start {
        return None;
    }
    let title_start = skip_blanks_and_newline(text, destination.end);
    let title = (title_start > destination.end)
        .then(|| scan_title(text, title_start))
        .flatten()
        .and_then(|title| Some((line_end(text, title.end)?, title)));
    if let Some((end, title)) = title {
        return Some(DefinitionScan {
            label: label.inner,
            destination: destination.inner,
            title: Some(title.inner),
            content_end: title.end,
            end,
        });
    }
    Some(DefinitionScan {
        label: label.inner,
        destination: destination.inner,
        title: None,
        content_end: destination.end,
        end: line_end(text, destination.end)?,
    })
}

fn line_end(text: &str, at: usize) -> Option<usize> {
    let rest = text[at..].trim_start_matches([' ', '\t', '\r']);
    let index = text.len() - rest.len();
    if rest.is_empty() {
        return Some(index);
    }
    rest.starts_with('\n').then_some(index + 1)
}
