use saphyr_parser::ScalarStyle;

use crate::Value;

const INDENT: usize = 2;

/// Where a scalar goes, which limits how it can be spelled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Key,
    Flow,
    /// After a key or a dash, with the column for the lines below it.
    Block(usize),
}

/// What a value belongs to in a block collection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parent {
    Key,
    Dash,
}

/// Writes what follows the colon or the dash of a parent that starts at `column`.
pub(crate) fn write_block(
    output: &mut String,
    value: &Value,
    column: usize,
    parent: Parent,
    style: Option<ScalarStyle>,
) {
    let inner = column + INDENT;
    let separate = |output: &mut String, index: usize| {
        if index == 0 && parent == Parent::Dash {
            output.push(' ');
        } else {
            output.push('\n');
            push_indent(output, inner);
        }
    };
    match value {
        Value::List(items) if !items.is_empty() => {
            for (index, item) in items.iter().enumerate() {
                separate(output, index);
                output.push('-');
                write_block(output, item, inner, Parent::Dash, None);
            }
        }
        Value::Map(entries) if !entries.is_empty() => {
            for (index, (key, value)) in entries.iter().enumerate() {
                separate(output, index);
                write_entry(output, key, value, inner);
            }
        }
        _ => {
            output.push(' ');
            write_scalar(output, value, Place::Block(inner), style);
        }
    }
}

pub(crate) fn write_entry(output: &mut String, key: &str, value: &Value, column: usize) {
    write_key(output, key, None);
    output.push(':');
    write_block(output, value, column, Parent::Key, None);
}

pub(crate) fn write_flow(output: &mut String, value: &Value, style: Option<ScalarStyle>) {
    match value {
        Value::List(items) if !items.is_empty() => {
            output.push_str("[ ");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_flow(output, item, None);
            }
            output.push_str(" ]");
        }
        Value::Map(entries) if !entries.is_empty() => {
            output.push_str("{ ");
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_flow_entry(output, key, value);
            }
            output.push_str(" }");
        }
        _ => write_scalar(output, value, Place::Flow, style),
    }
}

pub(crate) fn write_flow_entry(output: &mut String, key: &str, value: &Value) {
    write_key(output, key, None);
    output.push_str(": ");
    write_flow(output, value, None);
}

pub(crate) fn write_key(output: &mut String, key: &str, style: Option<ScalarStyle>) {
    write_string(output, key, Place::Key, style);
}

pub(crate) fn push_indent(output: &mut String, column: usize) {
    output.extend(std::iter::repeat_n(' ', column));
}

fn write_scalar(output: &mut String, value: &Value, place: Place, style: Option<ScalarStyle>) {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Integer(number) => output.push_str(&number.to_string()),
        Value::Float(number) => write_float(output, *number),
        Value::String(text) => write_string(output, text, place, style),
        Value::List(_) => output.push_str("[]"),
        Value::Map(_) => output.push_str("{}"),
    }
}

fn write_float(output: &mut String, number: f64) {
    if number.is_nan() {
        output.push_str(".nan");
    } else if number.is_infinite() {
        output.push_str(if number < 0.0 { "-.inf" } else { ".inf" });
    } else {
        output.push_str(ryu_js::Buffer::new().format_finite(number));
    }
}

/// Writes a string so that every YAML 1.2 reader gets the same string back.
///
/// `style` is the spelling to keep. The rules for the others are the ones of the `yaml` package,
/// which writes the files of the mobile app.
fn write_string(output: &mut String, text: &str, place: Place, style: Option<ScalarStyle>) {
    if text.chars().any(needs_escape) {
        return write_double_quoted(output, text);
    }
    match (style, place) {
        (Some(ScalarStyle::DoubleQuoted), _) => write_double_quoted(output, text),
        (Some(ScalarStyle::SingleQuoted), _) => write_single_quoted(output, text),
        (Some(style @ (ScalarStyle::Literal | ScalarStyle::Folded)), Place::Block(column))
            if is_block_text(text) =>
        {
            write_block_text(output, text, column, style);
        }
        (_, Place::Block(column)) if text.contains('\n') && is_block_text(text) => {
            write_block_text(output, text, column, ScalarStyle::Literal);
        }
        _ if is_plain(text, place) => output.push_str(text),
        _ if text.contains('"') && !text.contains('\'') => write_single_quoted(output, text),
        _ => write_double_quoted(output, text),
    }
}

fn needs_escape(c: char) -> bool {
    (c.is_control() && !matches!(c, '\t' | '\n'))
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
}

fn is_plain(text: &str, place: Place) -> bool {
    let is_flow_unsafe = |c: char| matches!(c, '[' | ']' | '{' | '}' | ',');
    let starts_like_syntax = text.starts_with([
        '\t', ' ', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`',
    ]) || matches!(text, "?" | "-")
        || ["? ", "- ", "?\t", "-\t"]
            .iter()
            .any(|marker| text.starts_with(marker))
        || (place == Place::Key && (text.starts_with("---") || text.starts_with("...")));
    !(starts_like_syntax
        || text.contains('\n')
        || text.ends_with([' ', '\t', ':'])
        || [": ", ":\t", " #", "\t#"]
            .iter()
            .any(|mark| text.contains(mark))
        || (place == Place::Flow && text.contains(is_flow_unsafe))
        || reads_as_another_type(text))
}

/// Tells whether the YAML 1.2 core schema reads a plain scalar as something else than a string.
fn reads_as_another_type(text: &str) -> bool {
    let is_radix = |prefix: &str, radix: u32| {
        text.strip_prefix(prefix)
            .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix)))
    };
    is_radix("0x", 16) || is_radix("0o", 8) || !matches!(Value::from_plain(text), Value::String(_))
}

fn write_single_quoted(output: &mut String, text: &str) {
    if text.contains('\n') {
        return write_double_quoted(output, text);
    }
    output.push('\'');
    output.push_str(&text.replace('\'', "''"));
    output.push('\'');
}

fn write_double_quoted(output: &mut String, text: &str) {
    output.push('"');
    for c in text.chars() {
        match c {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{8}' => output.push_str("\\b"),
            '\u{c}' => output.push_str("\\f"),
            '\0' => output.push_str("\\0"),
            '\u{7}' => output.push_str("\\a"),
            '\u{b}' => output.push_str("\\v"),
            '\u{1b}' => output.push_str("\\e"),
            c if needs_escape(c) => {
                let code = u32::from(c);
                output.push_str(&if code <= 0xff {
                    format!("\\x{code:02x}")
                } else {
                    format!("\\u{code:04x}")
                });
            }
            c => output.push(c),
        }
    }
    output.push('"');
}

/// A block scalar cannot show where a text ends when its last line has only blanks, and the blank
/// lines after it would become part of a text that ends with more than one line break.
fn is_block_text(text: &str) -> bool {
    let last_line = text.rsplit('\n').next().unwrap_or_default();
    let ends_in_blanks = !last_line.is_empty() && last_line.trim().is_empty();
    !text.trim().is_empty() && !ends_in_blanks && !text.ends_with("\n\n")
}

fn write_block_text(output: &mut String, text: &str, column: usize, style: ScalarStyle) {
    let content = text.strip_suffix('\n').unwrap_or(text);
    let is_one_line = !content.contains('\n');
    output.push(if style == ScalarStyle::Folded && is_one_line {
        '>'
    } else {
        '|'
    });
    if text.trim_start_matches('\n').starts_with(' ') {
        output.push_str(&INDENT.to_string());
    }
    if content.len() == text.len() {
        output.push('-');
    }
    for line in content.split('\n') {
        output.push('\n');
        if !line.is_empty() {
            push_indent(output, column);
            output.push_str(line);
        }
    }
}
