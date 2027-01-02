use language::tr;
use std::{borrow::Cow, ops::Range};

use indexmap::{IndexMap, IndexSet};
use jiff::{Timestamp, Zoned, civil, tz::TimeZone};
use unicode_normalization::UnicodeNormalization;

/// A custom value can use others, this many levels deep.
const DEEPEST_VALUE: usize = 8;
pub(crate) const ISO_DATE: &str = "yyyy-MM-dd";
const DATE_TOKENS: [&str; 14] = [
    "yyyy", "yy", "MM", "M", "dd", "d", "HH", "H", "mm", "m", "ss", "s", "ww", "w",
];

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    #[error("{}", tr!("a template value cannot be empty"))]
    Empty,
    #[error("{}", tr!("\"{filter}\" is not a template filter", filter = .0))]
    InvalidFilter(String),
    #[error("{}", tr!("there is no template filter \"{filter}\"", filter = .0))]
    UnknownFilter(String),
    #[error("{}", tr!("\"{text}\" is not a date", text = .0))]
    NotADate(String),
    #[error("{}", tr!("the custom value \"{name}\" uses itself", name = .0))]
    Recursive(String),
}

/// What the values of a template stand for.
#[derive(Clone, Debug)]
pub struct Context<'a> {
    pub now: &'a Zoned,
    pub vault_name: &'a str,
    pub vault_path: &'a str,
    pub template_name: &'a str,
    pub note_title: &'a str,
    pub note_file_name: &'a str,
    pub note_folder: &'a str,
    /// Expressions by the name of the value.
    pub custom: Option<&'a IndexMap<String, String>>,
}

enum Value {
    Now,
    Text(String),
}

/// The values that every template has.
pub(crate) const BUILT_IN: [&str; 12] = [
    "now",
    "date.today",
    "date.year",
    "date.month",
    "date.day",
    "date.week",
    "note.title",
    "note.fileName",
    "note.folder",
    "vault.name",
    "vault.path",
    "template.name",
];

impl Context<'_> {
    fn built_in(&self, name: &str) -> Option<Value> {
        let date = |pattern| Value::Text(format_date(&self.now.datetime(), pattern));
        let text = |text: &str| Value::Text(text.to_owned());
        Some(match name {
            "now" => Value::Now,
            "date.today" => date(ISO_DATE),
            "date.year" => date("yyyy"),
            "date.month" => date("MM"),
            "date.day" => date("dd"),
            "date.week" => date("ww"),
            "note.title" => text(self.note_title),
            "note.fileName" => text(self.note_file_name),
            "note.folder" => text(self.note_folder),
            "vault.name" => text(self.vault_name),
            "vault.path" => text(self.vault_path),
            "template.name" => text(self.template_name),
            _ => return None,
        })
    }

    fn text_of(&self, value: Value) -> String {
        match value {
            Value::Now => iso_time(self.now),
            Value::Text(text) => text,
        }
    }

    fn date(&self, value: Value) -> Result<civil::DateTime, RenderError> {
        match value {
            Value::Now => Ok(self.now.datetime()),
            Value::Text(text) => {
                parse_date(&text, self.now.time_zone()).ok_or(RenderError::NotADate(text))
            }
        }
    }
}

/// UTC with milliseconds, as JavaScript writes a time.
pub(crate) fn iso_time(time: &Zoned) -> String {
    let time = properties::Timestamp::from(time.timestamp());
    time.as_str().to_owned()
}

/// A date alone means that day, in any time zone.
fn parse_date(text: &str, zone: &TimeZone) -> Option<civil::DateTime> {
    if let Ok(time) = text.parse::<Timestamp>() {
        return Some(time.to_zoned(zone.clone()).datetime());
    }
    text.parse().ok()
}

/// Writes a date with the tokens `yyyy yy MM M dd d HH H mm m ss s ww w`, where `ww` is the ISO
/// week. Everything else in the pattern stays.
pub fn format_date(date: &civil::DateTime, pattern: &str) -> String {
    let mut text = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(next) = rest.chars().next() {
        let Some(token) = DATE_TOKENS.iter().find(|token| rest.starts_with(**token)) else {
            text.push(next);
            rest = &rest[next.len_utf8()..];
            continue;
        };
        rest = &rest[token.len()..];
        let number = match &token[..1] {
            "y" if token.len() == 2 => date.year().rem_euclid(100).into(),
            "y" => i32::from(date.year()),
            "M" => date.month().into(),
            "d" => date.day().into(),
            "H" => date.hour().into(),
            "m" => date.minute().into(),
            "s" => date.second().into(),
            _ => date.date().iso_week_date().week().into(),
        };
        let width = if token.len() == 2 { 2 } else { 1 };
        text.push_str(&format!("{number:0width$}"));
    }
    text
}

/// Replaces each `{{ value | filter }}`. A name that means nothing gives an empty text.
pub fn render(source: &str, context: &Context<'_>) -> Result<String, RenderError> {
    render_within(source, context, &mut Vec::new())
}

/// Like [`render`], but a name that means nothing stays as it was written, so that nothing goes
/// missing from the text of a note.
pub(crate) fn render_text(source: &str, context: &Context<'_>) -> Result<String, RenderError> {
    let mut text = String::with_capacity(source.len());
    let mut end = 0;
    for (range, expression) in placeholders(source) {
        text.push_str(&source[end..range.start]);
        match unknown_name(expression, context.custom) {
            Some(_) => text.push_str(&source[range.clone()]),
            None => text.push_str(&render_value(expression, context)?),
        }
        end = range.end;
    }
    text.push_str(&source[end..]);
    Ok(text)
}

/// The name in an expression that stands for nothing and has no `default`.
fn unknown_name<'a>(
    expression: &'a str,
    custom: Option<&IndexMap<String, String>>,
) -> Option<&'a str> {
    let segments = split_outside_syntax(expression, '|');
    let mut segments = segments.into_iter().filter(|segment| !segment.is_empty());
    let name = segments.next()?;
    let is_known =
        BUILT_IN.contains(&name) || custom.is_some_and(|custom| custom.contains_key(name));
    let has_default =
        segments.any(|segment| Filter::parse(segment).is_ok_and(|filter| filter.name == "default"));
    (!is_known && !has_default).then_some(name)
}

/// The names in these texts and in the custom values that stand for nothing, each one once.
pub fn unknown_values<'a>(
    sources: impl IntoIterator<Item = &'a str>,
    custom: Option<&'a IndexMap<String, String>>,
) -> Vec<&'a str> {
    let expressions = |source: &'a str| placeholders(source).map(|(_, expression)| expression);
    let mut used: Vec<_> = sources.into_iter().flat_map(expressions).collect();
    for value in custom.into_iter().flat_map(IndexMap::values) {
        match value.contains("{{") {
            true => used.extend(expressions(value)),
            false => used.push(value),
        }
    }
    let names = used
        .into_iter()
        .filter_map(|expression| unknown_name(expression, custom));
    let names: IndexSet<_> = names.collect();
    names.into_iter().collect()
}

/// The text of one expression, such as `now | date("HH:mm")`.
pub fn render_value(expression: &str, context: &Context<'_>) -> Result<String, RenderError> {
    render_expression(expression, context, &mut Vec::new())
}

fn render_within<'a>(
    source: &'a str,
    context: &'a Context<'_>,
    active: &mut Vec<&'a str>,
) -> Result<String, RenderError> {
    let mut text = String::with_capacity(source.len());
    let mut end = 0;
    for (range, expression) in placeholders(source) {
        text.push_str(&source[end..range.start]);
        text.push_str(&render_expression(expression, context, active)?);
        end = range.end;
    }
    text.push_str(&source[end..]);
    Ok(text)
}

/// Each `{{ expression }}` with its place.
pub(crate) fn placeholders(source: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let start = from + source[from..].find("{{")?;
            let content = &source[start + 2..];
            let length = content.find(['{', '}']).unwrap_or(content.len());
            if length > 0 && content[length..].starts_with("}}") {
                from = start + 2 + length + 2;
                return Some((start..from, content[..length].trim()));
            }
            from = start + 1;
        }
    })
}

fn render_expression<'a>(
    expression: &'a str,
    context: &'a Context<'_>,
    active: &mut Vec<&'a str>,
) -> Result<String, RenderError> {
    let segments = split_outside_syntax(expression, '|');
    let mut segments = segments.into_iter().filter(|segment| !segment.is_empty());
    let name = segments.next().ok_or(RenderError::Empty)?;
    let mut value = resolve(name, context, active)?;
    for segment in segments {
        value = Value::Text(Filter::parse(segment)?.apply(value, context)?);
    }
    Ok(context.text_of(value))
}

fn resolve<'a>(
    name: &'a str,
    context: &'a Context<'_>,
    active: &mut Vec<&'a str>,
) -> Result<Value, RenderError> {
    if let Some(value) = context.built_in(name) {
        return Ok(value);
    }
    let Some(expression) = context.custom.and_then(|custom| custom.get(name)) else {
        return Ok(Value::Text(String::new()));
    };
    if active.len() >= DEEPEST_VALUE || active.contains(&name) {
        return Err(RenderError::Recursive(name.to_owned()));
    }
    active.push(name);
    let text = if expression.contains("{{") {
        render_within(expression, context, active)
    } else {
        render_expression(expression, context, active)
    };
    active.pop();
    text.map(Value::Text)
}

/// Splits at separators that are not in quotes or parentheses.
pub(crate) fn split_outside_syntax(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut depth = 0;
    let mut previous = '\0';
    for (index, character) in text.char_indices() {
        match character {
            _ if quote.is_some() => {
                if quote == Some(character) && previous != '\\' {
                    quote = None;
                }
            }
            '"' | '\'' => quote = Some(character),
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if character == separator && depth == 0 => {
                parts.push(text[start..index].trim());
                start = index + character.len_utf8();
            }
            _ => {}
        }
        previous = character;
    }
    parts.push(text[start..].trim());
    parts
}

pub(crate) struct Filter<'a> {
    pub name: &'a str,
    pub arguments: Vec<String>,
}

impl<'a> Filter<'a> {
    /// `name` or `name(argument, "argument")`.
    pub fn parse(segment: &'a str) -> Result<Self, RenderError> {
        let segment = segment.trim();
        let invalid = || RenderError::InvalidFilter(segment.to_owned());
        let (name, arguments) = match segment.split_once('(') {
            Some((name, rest)) => {
                let arguments = rest.strip_suffix(')').ok_or_else(invalid)?;
                (name, Some(arguments))
            }
            None => (segment, None),
        };
        if !is_name(name) {
            return Err(invalid());
        }
        let arguments = arguments.filter(|arguments| !arguments.trim().is_empty());
        let arguments = arguments.map(|arguments| split_outside_syntax(arguments, ','));
        Ok(Self {
            name,
            arguments: arguments
                .into_iter()
                .flatten()
                .map(|argument| unquote(argument).into_owned())
                .collect(),
        })
    }

    fn argument(&self, index: usize) -> &str {
        self.arguments.get(index).map_or("", String::as_str)
    }

    fn apply(&self, value: Value, context: &Context<'_>) -> Result<String, RenderError> {
        if self.name == "date" {
            let pattern = self.arguments.first().map_or(ISO_DATE, String::as_str);
            return Ok(format_date(&context.date(value)?, pattern));
        }
        let text = context.text_of(value);
        Ok(match self.name {
            "slug" => slug(&text),
            "lower" => text.to_lowercase(),
            "upper" => text.to_uppercase(),
            "title" => capitalize_words(&text),
            "trim" => text.trim().to_owned(),
            "default" if text.trim().is_empty() => self.argument(0).to_owned(),
            "default" => text,
            "replace" => text.replace(self.argument(0), self.argument(1)),
            name => return Err(RenderError::UnknownFilter(name.to_owned())),
        })
    }
}

/// A letter, then letters, digits, `_` and `-`.
pub(crate) fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn unquote(argument: &str) -> Cow<'_, str> {
    let quote = argument.chars().next().filter(|c| matches!(c, '"' | '\''));
    let inner = quote.and_then(|quote| {
        let inner = argument.strip_prefix(quote)?.strip_suffix(quote)?;
        Some((quote, inner))
    });
    match inner {
        Some((quote, inner)) if inner.contains('\\') => inner
            .replace(&format!("\\{quote}"), &quote.to_string())
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .into(),
        Some((_, inner)) => inner.into(),
        None => argument.into(),
    }
}

/// Small letters and digits without accents, and one `-` for everything between them.
pub(crate) fn slug(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let letters = text.trim().to_lowercase();
    for c in letters.nfkd() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !matches!(c, '\u{300}'..='\u{36f}') && !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(slug.trim_end_matches('-').len());
    slug
}

fn capitalize_words(text: &str) -> String {
    let mut capitalized = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        let mut letters = word.chars();
        capitalized.extend(letters.next().into_iter().flat_map(char::to_uppercase));
        capitalized.push_str(&letters.as_str().to_lowercase());
    }
    capitalized
}
