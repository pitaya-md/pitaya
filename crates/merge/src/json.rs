use language::tr;
use std::fmt;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, de};
use thiserror::Error;

const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("the text is not valid JSON"))]
pub struct InvalidJson;

/// Merges objects key by key and prints the result as `JSON.stringify(value, null, 2)` does. When
/// both sides changed a value that is not an object, the remote one wins. A deleted key stays deleted
/// unless the other side changed its value. When both sides added an object under one key, the remote
/// one wins whole, unless both have only texts, such as the color of each tag.
pub fn merge_json(ancestor: &[u8], local: &[u8], remote: &[u8]) -> Result<Vec<u8>, InvalidJson> {
    let ancestor = Json::parse(ancestor)?;
    let local = Json::parse(local)?;
    let remote = Json::parse(remote)?;
    let mut text = String::new();
    if let Some(merged) = merge(Some(&ancestor), Some(&local), Some(&remote)) {
        merged.print(&mut text, 0);
    }
    text.push('\n');
    Ok(text.into_bytes())
}

/// `None` stands for a missing key.
fn merge(ancestor: Option<&Json>, local: Option<&Json>, remote: Option<&Json>) -> Option<Json> {
    if local == ancestor {
        return remote.cloned();
    }
    if remote == ancestor {
        return local.cloned();
    }
    let nothing = Members::default();
    let (ancestor, local, remote) = match (ancestor, local, remote) {
        (Some(Json::Object(ancestor)), Some(Json::Object(local)), Some(Json::Object(remote))) => {
            (ancestor, local, remote)
        }
        (None, Some(Json::Object(local)), Some(Json::Object(remote)))
            if local.has_only_texts() && remote.has_only_texts() =>
        {
            (&nothing, local, remote)
        }
        _ => return remote.or(local).cloned(),
    };
    let sides = [&ancestor.0, &local.0, &remote.0];
    let mut merged = Members::default();
    for key in sides.iter().flat_map(|members| members.keys()) {
        if merged.0.contains_key(key) {
            continue;
        }
        let [ancestor, local, remote] = sides.map(|members| members.get(key));
        if let Some(value) = merge(ancestor, local, remote) {
            merged.0.insert(key.clone(), value);
        }
    }
    merged.order_like_javascript();
    Some(Json::Object(merged))
}

#[derive(Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Members),
}

#[derive(Clone, Default, PartialEq)]
struct Members(IndexMap<String, Json>);

impl Members {
    fn has_only_texts(&self) -> bool {
        self.0
            .values()
            .all(|value| matches!(value, Json::String(_)))
    }

    /// JavaScript objects list array indices first, in ascending order.
    fn order_like_javascript(&mut self) {
        if self.0.keys().any(|key| array_index(key).is_some()) {
            self.0
                .sort_by_cached_key(|key, _| array_index(key).map_or((1, 0), |index| (0, index)));
        }
    }
}

fn array_index(key: &str) -> Option<u32> {
    let has_leading_zero = key.len() > 1 && key.starts_with('0');
    if has_leading_zero || !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    key.parse().ok().filter(|&index| index != u32::MAX)
}

impl Json {
    fn parse(text: &[u8]) -> Result<Self, InvalidJson> {
        let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
        serde_json::from_slice(text).map_err(|_| InvalidJson)
    }

    fn print(&self, out: &mut String, depth: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Number(number) => out.push_str(ryu_js::Buffer::new().format(*number)),
            Self::String(string) => print_string(string, out),
            Self::Array(items) => print_items(items, ['[', ']'], out, depth, |item, out| {
                item.print(out, depth + 1);
            }),
            Self::Object(Members(members)) => {
                print_items(members, ['{', '}'], out, depth, |(key, value), out| {
                    print_string(key, out);
                    out.push_str(": ");
                    value.print(out, depth + 1);
                });
            }
        }
    }
}

fn print_items<T>(
    items: impl IntoIterator<Item = T>,
    [open, close]: [char; 2],
    out: &mut String,
    depth: usize,
    print: impl Fn(T, &mut String),
) {
    out.push(open);
    let mut is_empty = true;
    for item in items {
        if !is_empty {
            out.push(',');
        }
        is_empty = false;
        print_line_start(out, depth + 1);
        print(item, out);
    }
    if !is_empty {
        print_line_start(out, depth);
    }
    out.push(close);
}

fn print_line_start(out: &mut String, depth: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n("  ", depth));
}

fn print_string(string: &str, out: &mut String) {
    out.push('"');
    for character in string.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\u{1f}' => out.push_str(&format!("\\u{:04x}", u32::from(character))),
            _ => out.push(character),
        }
    }
    out.push('"');
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> de::Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Number(value as f64))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Number(value as f64))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
        Ok(Json::Number(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Json, E> {
        Ok(Json::String(value))
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, mut items: A) -> Result<Json, A::Error> {
        let mut array = Vec::new();
        while let Some(item) = items.next_element()? {
            array.push(item);
        }
        Ok(Json::Array(array))
    }

    fn visit_map<A: de::MapAccess<'de>>(self, mut entries: A) -> Result<Json, A::Error> {
        let mut members = Members::default();
        while let Some((key, value)) = entries.next_entry()? {
            members.0.insert(key, value);
        }
        members.order_like_javascript();
        Ok(Json::Object(members))
    }
}
