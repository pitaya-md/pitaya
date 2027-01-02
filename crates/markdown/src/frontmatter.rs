use language::tr;
use std::{borrow::Cow, ops::Range};

use rustc_hash::FxHashSet;
use saphyr_parser::{Event, Marker, Parser, ScalarStyle, ScanError, Span as YamlSpan, StrInput};

use crate::{
    Conflict, Span, chars::is_script_whitespace, conflict::find_conflicts, cursor::LineBounds,
};

/// Aliases can repeat a value many times. This bounds the values that one frontmatter holds.
const MAX_VALUES: usize = 100_000;
const MAX_DEPTH: usize = 100;

/// The YAML block at the start of a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Frontmatter {
    /// The end of the closing line, with its line ending.
    end: usize,
    /// The source between the marker lines.
    yaml: Range<usize>,
    /// The end of the closing marker.
    closing_end: usize,
    /// The braces around the properties, when the block is a flow mapping.
    braces: Option<Range<usize>>,
    properties: Result<Vec<Property>, FrontmatterError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub key: String,
    pub key_range: Range<usize>,
    pub value: Value,
    pub value_range: Range<usize>,
    pub(crate) shape: Shape,
}

/// How the source spells a value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    /// Nothing is written.
    Empty,
    Alias,
    Scalar(ScalarStyle),
    List {
        is_flow: bool,
        items: Vec<Layout>,
    },
    Map {
        is_flow: bool,
        entries: Vec<EntryLayout>,
    },
}

/// A value in the source. The range starts at its anchor or tag and has no comment after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    pub(crate) range: Range<usize>,
    pub(crate) shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EntryLayout {
    pub(crate) key: Range<usize>,
    pub(crate) value: Layout,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", tr!("{message} at line {line}, column {column}"))]
pub struct FrontmatterError {
    message: String,
    /// Byte offset in the source.
    pub offset: usize,
    /// Counted from 1.
    pub line: usize,
    /// Counted from 1, in characters.
    pub column: usize,
}

impl FrontmatterError {
    pub fn message(&self) -> &str {
        &self.message
    }
}

pub(crate) struct FrontmatterBounds {
    pub(crate) end: usize,
    pub(crate) yaml: Range<usize>,
    closing_end: usize,
}

/// Finds a `---` line at the start of the source and the `---` or `...` line that closes it.
pub(crate) fn locate(source: &str) -> Option<FrontmatterBounds> {
    let opening = LineBounds::at(source, 0);
    if opening.text(source) != "---" || opening.next == opening.end {
        return None;
    }
    let mut next = opening.next;
    while next < source.len() {
        let line = LineBounds::at(source, next);
        if matches!(
            line.text(source).trim_end_matches(is_script_whitespace),
            "---" | "..."
        ) {
            return Some(FrontmatterBounds {
                end: line.next,
                yaml: opening.next..line.start,
                closing_end: line.start + 3,
            });
        }
        next = line.next;
    }
    None
}

impl Frontmatter {
    /// Reads the block at the start of `source` without parsing the body.
    pub fn read(source: &str) -> Option<Self> {
        locate(source).map(|bounds| Self::parse(source, bounds))
    }

    pub(crate) fn parse(source: &str, bounds: FrontmatterBounds) -> Self {
        let yaml = &source[bounds.yaml.clone()];
        let (braces, properties) = match YamlReader::new(source, bounds.yaml.start, yaml).read() {
            Ok((braces, properties)) => (braces, Ok(properties)),
            Err(error) => {
                let conflicts = find_conflicts(source, bounds.yaml.clone());
                let error = conflicts.first().map_or(error, |conflict| {
                    let offset = conflict.opening.start();
                    FrontmatterError {
                        message: tr!("two versions of them wait for a choice").into(),
                        offset,
                        line: source[..offset].matches('\n').count() + 1,
                        column: 1,
                    }
                });
                (None, Err(error))
            }
        };
        Self {
            braces,
            properties,
            end: bounds.end,
            yaml: bounds.yaml,
            closing_end: bounds.closing_end,
        }
    }

    /// The whole block, up to where the body starts.
    pub fn range(&self) -> Range<usize> {
        0..self.end
    }

    /// The properties that two devices changed, without blocks. [`Self::resolve`] takes their spans.
    pub fn conflicts(&self, source: &str) -> Vec<Conflict> {
        find_conflicts(source, self.yaml.clone())
    }

    /// Turns a span of [`Self::conflicts`] into a range of the source.
    pub fn resolve(&self, span: Span) -> Range<usize> {
        span.start()..span.end()
    }

    pub fn yaml_range(&self) -> Range<usize> {
        self.yaml.clone()
    }

    pub fn closing_marker(&self) -> Range<usize> {
        self.yaml.end..self.closing_end
    }

    pub(crate) fn braces(&self) -> Option<Range<usize>> {
        self.braces.clone()
    }

    pub fn properties(&self) -> Result<&[Property], &FrontmatterError> {
        self.properties.as_deref()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.properties
            .as_ref()
            .ok()?
            .iter()
            .find(|property| property.key == key)
            .map(|property| &property.value)
    }

    /// The strings and numbers of a list property. Any other shape has none.
    pub fn string_list(&self, key: &str) -> Vec<String> {
        let Some(Value::List(values)) = self.get(key) else {
            return Vec::new();
        };
        values
            .iter()
            .filter_map(|value| match value {
                Value::String(text) => Some(text.clone()),
                Value::Integer(_) | Value::Float(_) => Some(value.to_text().into_owned()),
                Value::Null | Value::Bool(_) | Value::List(_) | Value::Map(_) => None,
            })
            .collect()
    }
}

struct YamlReader<'a> {
    source: &'a str,
    yaml_start: usize,
    yaml: &'a str,
    parser: Parser<'a, StrInput<'a>>,
    /// Byte offset of a character position, so that ascending lookups stay linear.
    last_position: (usize, usize),
    anchors: Vec<(usize, Value)>,
    values: usize,
}

impl<'a> YamlReader<'a> {
    fn new(source: &'a str, yaml_start: usize, yaml: &'a str) -> Self {
        Self {
            source,
            yaml_start,
            yaml,
            parser: Parser::new_from_str(yaml),
            last_position: (0, 0),
            anchors: Vec::new(),
            values: 0,
        }
    }

    /// The parser counts characters. Returns the byte offset in the source.
    fn offset(&mut self, marker: &Marker) -> usize {
        let index = marker.index();
        let (mut chars, mut bytes) = self.last_position;
        if index < chars {
            (chars, bytes) = (0, 0);
        }
        bytes += self.yaml[bytes..]
            .chars()
            .take(index - chars)
            .map(char::len_utf8)
            .sum::<usize>();
        self.last_position = (index, bytes);
        self.yaml_start + bytes
    }

    fn error(&mut self, message: &str, marker: &Marker) -> FrontmatterError {
        let offset = self.offset(marker);
        let before = &self.source[..offset];
        let line_start = before.rfind('\n').map_or(0, |index| index + 1);
        FrontmatterError {
            message: message.to_owned(),
            offset,
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
        }
    }

    fn next(&mut self) -> Result<(Event<'a>, YamlSpan), FrontmatterError> {
        match self.parser.next_event() {
            Some(Ok(event)) => Ok(event),
            Some(Err(error)) => Err(self.scan_error(&error)),
            None => Ok((Event::StreamEnd, YamlSpan::empty(Marker::new(0, 1, 0)))),
        }
    }

    fn scan_error(&mut self, error: &ScanError) -> FrontmatterError {
        self.error(error.info(), error.marker())
    }

    fn read(mut self) -> Result<(Option<Range<usize>>, Vec<Property>), FrontmatterError> {
        let mut root = (None, Vec::new());
        loop {
            let (event, span) = self.next()?;
            match event {
                Event::MappingStart(..) => root = self.read_root(span)?,
                Event::Scalar(text, ScalarStyle::Plain, _, _) if is_null(&text) => {}
                Event::Scalar(..) | Event::SequenceStart(..) | Event::Alias(_) => {
                    return Err(self.error(
                        tr!("Frontmatter must contain a YAML mapping").as_str(),
                        &span.start,
                    ));
                }
                Event::StreamEnd => return Ok(root),
                Event::Nothing
                | Event::StreamStart
                | Event::DocumentStart(_)
                | Event::DocumentEnd
                | Event::SequenceEnd
                | Event::MappingEnd => {}
            }
        }
    }

    fn read_root(
        &mut self,
        span: YamlSpan,
    ) -> Result<(Option<Range<usize>>, Vec<Property>), FrontmatterError> {
        let start = self.offset(&span.start);
        let is_flow = self.source[content_start(self.source, start)..].starts_with('{');
        let mut properties = Vec::new();
        let mut keys = FxHashSet::default();
        loop {
            let (event, span) = self.next()?;
            if event == Event::MappingEnd {
                let end = self.offset(&span.start) + 1;
                return Ok((is_flow.then_some(start..end), properties));
            }
            let (key, layout, value) = self.read_entry(event, span, &mut keys, 1)?;
            properties.push(Property {
                key,
                key_range: layout.key,
                value,
                value_range: layout.value.range,
                shape: layout.value.shape,
            });
        }
    }

    fn read_entry(
        &mut self,
        event: Event<'a>,
        span: YamlSpan,
        keys: &mut FxHashSet<String>,
        depth: usize,
    ) -> Result<(String, EntryLayout, Value), FrontmatterError> {
        let start = span.start;
        let (key, key_layout) = self.read_value(event, span, depth)?;
        let key = key.into_key();
        if !keys.insert(key.clone()) {
            return Err(self.error(tr!("Map keys must be unique").as_str(), &start));
        }
        let (event, span) = self.next()?;
        let (value, mut layout) = self.read_value(event, span, depth)?;
        let key_end = key_layout.range.end;
        if layout.shape == Shape::Empty && layout.range.is_empty() {
            let end = colon_end(self.source, key_end).unwrap_or(key_end);
            layout.range = end..end;
        }
        let layout = EntryLayout {
            key: key_layout.range,
            value: layout,
        };
        Ok((key, layout, value))
    }

    /// Reads the value that `event` starts.
    fn read_value(
        &mut self,
        event: Event<'a>,
        span: YamlSpan,
        depth: usize,
    ) -> Result<(Value, Layout), FrontmatterError> {
        self.values += 1;
        if self.values > MAX_VALUES || depth > MAX_DEPTH {
            return Err(self.error(tr!("Frontmatter is too large").as_str(), &span.start));
        }
        let start = self.offset(&span.start);
        let (value, shape, end, anchor) = match event {
            Event::Scalar(text, style, anchor, tag) => {
                let has_properties = anchor > 0 || tag.is_some();
                let span_end = self.offset(&span.end).max(start);
                let (shape, end) = if style == ScalarStyle::Plain && text.is_empty() {
                    let end = if has_properties { span_end } else { start };
                    (Shape::Empty, end)
                } else {
                    let content = content_start(self.source, start);
                    let end = scalar_end(self.source, content..span_end, style);
                    (Shape::Scalar(style), end)
                };
                let value = if style == ScalarStyle::Plain && tag.is_none() {
                    Value::from_plain(&text)
                } else {
                    Value::String(text.into_owned())
                };
                (value, shape, end, anchor)
            }
            Event::SequenceStart(anchor, _) => {
                let mut values = Vec::new();
                let mut items: Vec<Layout> = Vec::new();
                let end = loop {
                    let (event, span) = self.next()?;
                    if event == Event::SequenceEnd {
                        break self.offset(&span.start);
                    }
                    let (value, layout) = self.read_value(event, span, depth + 1)?;
                    values.push(value);
                    items.push(layout);
                };
                // The span of a list without indentation starts at its first item, which can be a flow
                // list itself.
                let is_flow = self.source[end..].starts_with(']');
                let end = match items.last() {
                    Some(last) if !is_flow => last.range.end,
                    _ => end + 1,
                };
                let shape = Shape::List { is_flow, items };
                (Value::List(values), shape, end, anchor)
            }
            Event::MappingStart(anchor, _) => {
                let mut values = Vec::new();
                let mut entries: Vec<EntryLayout> = Vec::new();
                let mut keys = FxHashSet::default();
                let end = loop {
                    let (event, span) = self.next()?;
                    if event == Event::MappingEnd {
                        break self.offset(&span.start);
                    }
                    let (key, layout, value) =
                        self.read_entry(event, span, &mut keys, depth + 1)?;
                    values.push((key, value));
                    entries.push(layout);
                };
                let is_flow = self.source[end..].starts_with('}');
                let end = match entries.last() {
                    Some(last) if !is_flow => last.value.range.end,
                    _ => end + 1,
                };
                let shape = Shape::Map { is_flow, entries };
                (Value::Map(values), shape, end, anchor)
            }
            Event::Alias(anchor) => {
                let value = self
                    .anchors
                    .iter()
                    .rfind(|(id, _)| *id == anchor)
                    .map(|(_, value)| value.clone());
                let Some(value) = value else {
                    return Err(self.error(tr!("Unresolved alias").as_str(), &span.start));
                };
                self.values += value.len();
                (value, Shape::Alias, self.offset(&span.end), 0)
            }
            _ => return Err(self.error(tr!("Unexpected end of frontmatter").as_str(), &span.start)),
        };
        if anchor > 0 {
            self.anchors.push((anchor, value.clone()));
        }
        let layout = Layout {
            range: start..end.max(start),
            shape,
        };
        Ok((value, layout))
    }
}

impl Shape {
    /// Tells whether a blank line after the value in `range` would become part of it.
    pub(crate) fn takes_blank_lines(&self, source: &str, range: &Range<usize>) -> bool {
        match self {
            Self::Scalar(ScalarStyle::Literal | ScalarStyle::Folded) => {
                keeps_line_breaks(&source[content_start(source, range.start)..])
            }
            Self::List {
                is_flow: false,
                items,
            } => items
                .last()
                .is_some_and(|item| item.shape.takes_blank_lines(source, &item.range)),
            Self::Map {
                is_flow: false,
                entries,
            } => entries.last().is_some_and(|entry| {
                let value = &entry.value;
                value.shape.takes_blank_lines(source, &value.range)
            }),
            _ => false,
        }
    }
}

/// Skips the anchor and the tag of a value. Returns the end of the last one, if there are any.
pub(crate) fn node_properties_end(source: &str, start: usize) -> Option<usize> {
    let mut end = None;
    let mut at = start;
    while source[at..].starts_with(['&', '!']) {
        let token = at + node_property_len(&source[at..]);
        end = Some(token);
        at = skip_blanks(source, token);
    }
    end
}

/// The length of the anchor or tag that `text` starts with. A list or map can follow without a
/// blank, except in a tag such as `!<a[b]>`.
fn node_property_len(text: &str) -> usize {
    let verbatim = text.starts_with("!<").then(|| text.find('>')).flatten();
    let ends = |c: char| c.is_ascii_whitespace() || matches!(c, ',' | '[' | ']' | '{' | '}');
    let len = verbatim.map_or_else(|| text.find(ends), |last| Some(last + 1));
    len.unwrap_or(text.len())
}

/// Where the text of a value starts, after its anchor, its tag and the comments between them.
fn content_start(source: &str, start: usize) -> usize {
    let Some(mut at) = node_properties_end(source, start) else {
        return start;
    };
    loop {
        at = source.len() - source[at..].trim_start().len();
        if !source[at..].starts_with('#') {
            return at;
        }
        at = LineBounds::at(source, at).next;
    }
}

pub(crate) fn skip_blanks(source: &str, at: usize) -> usize {
    source.len() - source[at..].trim_start_matches([' ', '\t']).len()
}

/// The end of the colon that follows a key on the same line.
pub(crate) fn colon_end(source: &str, key_end: usize) -> Option<usize> {
    let at = skip_blanks(source, key_end);
    source[at..].starts_with(':').then_some(at + 1)
}

/// The parser counts the blanks and the comment after some scalars as part of them.
fn scalar_end(source: &str, range: Range<usize>, style: ScalarStyle) -> usize {
    let text = source.get(range.clone()).unwrap_or_default();
    let len = match style {
        ScalarStyle::Plain => text.len(),
        ScalarStyle::SingleQuoted => quoted_len(text, |bytes, at| {
            (bytes[at] == b'\'' && bytes.get(at + 1) == Some(&b'\'')).then_some(2)
        }),
        ScalarStyle::DoubleQuoted => {
            quoted_len(text, |bytes, at| (bytes[at] == b'\\').then_some(2))
        }
        ScalarStyle::Literal | ScalarStyle::Folded if keeps_line_breaks(text) => {
            strip_line_ending(text).len()
        }
        ScalarStyle::Literal | ScalarStyle::Folded => {
            let last = text.trim_end().len();
            LineBounds::at(text, last).end
        }
    };
    range.start + len
}

/// Tells whether the blank lines after a block scalar are part of it. `text` starts at its header.
fn keeps_line_breaks(text: &str) -> bool {
    text.split(|c: char| c.is_ascii_whitespace())
        .next()
        .is_some_and(|indicators| indicators.contains('+'))
}

fn strip_line_ending(text: &str) -> &str {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text)
}

/// `escape` returns the length of an escape sequence at a position.
fn quoted_len(text: &str, escape: impl Fn(&[u8], usize) -> Option<usize>) -> usize {
    let bytes = text.as_bytes();
    let Some(quote) = bytes.first() else {
        return 0;
    };
    let mut at = 1;
    while at < bytes.len() {
        if let Some(len) = escape(bytes, at) {
            at += len;
        } else if bytes[at] == *quote {
            return at + 1;
        } else {
            at += 1;
        }
    }
    text.len()
}

fn is_null(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
}

impl Value {
    /// Resolves a plain scalar with the YAML 1.2 core schema.
    pub(crate) fn from_plain(text: &str) -> Self {
        if is_null(text) {
            return Self::Null;
        }
        match text {
            "true" | "True" | "TRUE" => return Self::Bool(true),
            "false" | "False" | "FALSE" => return Self::Bool(false),
            ".nan" | ".NaN" | ".NAN" => return Self::Float(f64::NAN),
            _ => {}
        }
        Self::from_number(text).unwrap_or_else(|| Self::String(text.to_owned()))
    }

    fn from_number(text: &str) -> Option<Self> {
        for (prefix, radix) in [("0x", 16), ("0o", 8)] {
            if let Some(digits) = text.strip_prefix(prefix) {
                let is_number = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
                return is_number
                    .then(|| i64::from_str_radix(digits, radix).ok().map(Self::Integer))
                    .flatten();
            }
        }
        let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
        if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
            let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
            return Some(Self::Float(sign * f64::INFINITY));
        }
        let is_number = unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
            && unsigned.contains(|c: char| c.is_ascii_digit())
            && unsigned
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
        if !is_number {
            return None;
        }
        if unsigned.bytes().all(|byte| byte.is_ascii_digit())
            && let Ok(number) = text.parse()
        {
            return Some(Self::Integer(number));
        }
        text.parse().ok().map(Self::Float)
    }

    /// The number of values in this one, itself included.
    fn len(&self) -> usize {
        1 + match self {
            Self::List(items) => items.iter().map(Self::len).sum(),
            Self::Map(entries) => entries.iter().map(|(_, value)| 1 + value.len()).sum(),
            _ => 0,
        }
    }

    fn into_key(self) -> String {
        match self {
            Self::String(text) => text,
            Self::Null => String::new(),
            value => value.to_text().into_owned(),
        }
    }

    /// The value as text: numbers as JavaScript writes them, and collections as flow YAML.
    pub fn to_text(&self) -> Cow<'_, str> {
        match self {
            Self::Null => "null".into(),
            Self::Bool(true) => "true".into(),
            Self::Bool(false) => "false".into(),
            Self::Integer(number) => number.to_string().into(),
            Self::Float(number) => ryu_js::Buffer::new().format(*number).to_owned().into(),
            Self::String(text) => text.as_str().into(),
            Self::List(items) => {
                let items: Vec<_> = items.iter().map(Self::to_text).collect();
                format!("[ {} ]", items.join(", ")).into()
            }
            Self::Map(entries) => {
                let entries: Vec<_> = entries
                    .iter()
                    .map(|(key, value)| match value {
                        Self::Null => key.clone(),
                        value => format!("{key}: {}", value.to_text()),
                    })
                    .collect();
                format!("{{ {} }}", entries.join(", ")).into()
            }
        }
    }
}
