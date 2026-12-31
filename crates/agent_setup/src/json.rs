//! Changes one server in a JSON file and leaves every other byte as it was.

use std::{collections::HashMap, ops::Range};

use serde_json::{Value, json, value::RawValue};

use crate::Server;

/// The text after a change, and the parts of it that a person sees.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    pub after: String,
    pub removed: String,
    pub added: String,
}

pub(crate) fn has(text: &str, key: &str, server: &str) -> Option<Value> {
    let settings: Value = serde_json::from_str(text).ok()?;
    settings.get(key)?.get(server).cloned()
}

/// Puts the server under `key`. Nothing when the text is not plain JSON with an object there.
pub(crate) fn add(text: &str, key: &str, server: &Server) -> Option<Changed> {
    let blank = text.trim().is_empty();
    let text = if blank { "{}" } else { text };
    let wanted = json!({ "command": server.command, "args": server.arguments });
    let mut expected: Value = serde_json::from_str(text).ok()?;
    let servers = expected.as_object_mut()?.entry(key).or_insert(json!({}));
    servers
        .as_object_mut()?
        .insert(server.name.clone(), wanted.clone());

    let root = 0..text.len();
    let members = members(text, root.clone())?;
    let (place, name, value, depth) = match members.get(key) {
        Some(servers) => (servers.clone(), &*server.name, wanted, 1),
        None => (root, key, json!({ &server.name: wanted }), 0),
    };
    let mut changed = match remove_member(text, place.clone(), name) {
        Some((rest, removed)) if depth == 1 => {
            let place = self::members(&rest, 0..rest.len())?.remove(key)?;
            let (after, added) = insert(&rest, &place, name, &value, depth)?;
            Changed {
                after,
                removed,
                added,
            }
        }
        _ => {
            let (after, added) = insert(text, &place, name, &value, depth)?;
            Changed {
                after,
                removed: String::new(),
                added,
            }
        }
    };
    if blank {
        changed.after.push('\n');
    }
    (serde_json::from_str::<Value>(&changed.after).ok()? == expected).then_some(changed)
}

/// Nothing when the text is not plain JSON that has the server.
pub(crate) fn remove(text: &str, key: &str, server: &str) -> Option<Changed> {
    let mut expected: Value = serde_json::from_str(text).ok()?;
    expected
        .get_mut(key)?
        .as_object_mut()?
        .shift_remove(server)?;
    let place = members(text, 0..text.len())?.remove(key)?;
    let (after, removed) = remove_member(text, place, server)?;
    let is_right = serde_json::from_str::<Value>(&after).ok()? == expected;
    is_right.then_some(Changed {
        after,
        removed,
        added: String::new(),
    })
}

/// Where the values of the object at `place` are in the text.
fn members(text: &str, place: Range<usize>) -> Option<HashMap<String, Range<usize>>> {
    let object: HashMap<String, &RawValue> = serde_json::from_str(&text[place]).ok()?;
    let start = text.as_ptr().addr();
    let place = |value: &RawValue| {
        let from = value.get().as_ptr().addr() - start;
        from..from + value.get().len()
    };
    let members = object.into_iter();
    Some(members.map(|(name, value)| (name, place(value))).collect())
}

/// Puts a member at the start of the object, so that no other line changes.
fn insert(
    text: &str,
    object: &Range<usize>,
    name: &str,
    value: &Value,
    depth: usize,
) -> Option<(String, String)> {
    let start = object.start + text[object.clone()].find('{')? + 1;
    let is_empty = text[start..].trim_start().starts_with('}');
    let rest = &text[start..];
    let is_in_line = !rest.trim_start_matches([' ', '\t', '\r']).starts_with('\n');
    if is_in_line && !is_empty {
        let member = format!("{}:{value}", Value::from(name));
        return Some((format!("{}{member},{rest}", &text[..start]), member));
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let unit = indent(text);
    let outer = unit.repeat(depth);
    let own = format!("{outer}{unit}");
    let member = format!("{}: {value:#}", Value::from(name));
    let member: Vec<_> = member
        .lines()
        .map(|line| {
            let inner = line.trim_start_matches(' ');
            let levels = (line.len() - inner.len()) / 2;
            format!("{own}{}{inner}", unit.repeat(levels))
        })
        .collect();
    let member = member.join(newline);
    let after = match is_empty {
        true => format!(
            "{}{newline}{member}{newline}{outer}{}",
            &text[..start],
            rest.trim_start()
        ),
        false => format!("{}{newline}{member},{rest}", &text[..start]),
    };
    Some((after, member))
}

/// The whitespace before the first member.
fn indent(text: &str) -> String {
    let line = text.lines().find(|line| line.trim_start().starts_with('"'));
    let indent = line.map(|line| &line[..line.len() - line.trim_start().len()]);
    let indent = indent.filter(|indent| !indent.is_empty()).unwrap_or("  ");
    indent.to_owned()
}

fn remove_member(text: &str, object: Range<usize>, name: &str) -> Option<(String, String)> {
    let value = members(text, object)?.remove(name)?;
    let quoted = Value::from(name).to_string();
    let before = text[..value.start].trim_end().strip_suffix(':')?;
    let before = before.trim_end().strip_suffix(&quoted)?;
    let key = before.len();
    let line = before.trim_end_matches([' ', '\t']).len();
    let rest = &text[value.end..];
    let (from, to) = match rest.trim_start().strip_prefix(',') {
        Some(next) => (before.trim_end().len(), text.len() - next.len()),
        None => {
            let kept = before.trim_end();
            let kept = kept.strip_suffix(',').unwrap_or(kept);
            (kept.len(), value.end)
        }
    };
    let shown = match text[..line].ends_with('\n') {
        true => line..value.end,
        false => key..value.end,
    };
    let removed = text[shown].to_owned();
    Some((format!("{}{}", &text[..from], &text[to..]), removed))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const OURS: &str = "pitaya-notes-1a2b3c4d";

    fn server(vault: &str) -> Server {
        Server {
            name: OURS.to_owned(),
            command: "/opt/pitaya".to_owned(),
            arguments: ["mcp", "--vault", vault].map(str::to_owned).to_vec(),
        }
    }

    #[test]
    fn adding_and_removing_gives_back_the_same_bytes() {
        let files = [
            "{\n  \"mcpServers\": {\n    \"other\": { \"env\": { \"KEY\": \"s3cret\" } }\n  },\n  \"b\": 1\n}\n",
            "{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {}\r\n\t}\r\n}",
            "{\"mcpServers\":{\"other\":{\"a\":[1,2]}},\"n\":1e3}",
            "{\n    \"z\": \"\\u00e9 }{ \\\" \",\n    \"mcpServers\": { \"x\": null, \"y\": {} }\n}\n",
        ];
        for file in files {
            let added = add(file, "mcpServers", &server("/notes")).unwrap();
            assert!(!added.added.contains("s3cret"));
            assert_eq!(added.removed, "");
            assert!(has(&added.after, "mcpServers", OURS).is_some());
            let removed = remove(&added.after, "mcpServers", OURS).unwrap();
            assert_eq!(removed.removed, added.added);
            assert_eq!(removed.after, file);

            let moved = add(&added.after, "mcpServers", &server("/other")).unwrap();
            assert_eq!(moved.removed, added.added);
            assert_eq!(moved.after, added.after.replace("/notes", "/other"));
        }
    }

    #[test]
    fn a_file_without_servers_gets_the_key() {
        let added = add("", "servers", &server("/notes")).unwrap();
        assert_eq!(
            added.after,
            "{\n  \"servers\": {\n    \"pitaya-notes-1a2b3c4d\": {\n      \"command\": \"/opt/pitaya\",\n      \"args\": [\n        \"mcp\",\n        \"--vault\",\n        \"/notes\"\n      ]\n    }\n  }\n}\n"
        );
        let added = add("{\n  \"a\": 1\n}\n", "servers", &server("/notes")).unwrap();
        assert!(
            added.after.ends_with("  },\n  \"a\": 1\n}\n"),
            "{}",
            added.after
        );
    }

    #[test]
    fn a_file_that_would_lose_something_is_refused() {
        for file in [
            "{\n  // mine\n  \"servers\": {}\n}",
            "{ \"servers\": {}, }",
            "{ \"servers\": [] }",
            "[]",
            "{",
        ] {
            assert_eq!(add(file, "servers", &server("/notes")), None, "{file}");
        }
        assert_eq!(remove("{ \"servers\": {} }", "servers", OURS), None);
    }
}
