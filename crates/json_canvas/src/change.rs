use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use crate::{Area, ReadError, Side, cards::range_in};

/// What a person does to a canvas.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Moves a node, or gives it another size.
    Place { id: String, area: Area },
    /// Another text in a card with text.
    Text { id: String, text: String },
    /// Takes a node away, with the arrows from and to it, or an arrow.
    Remove { id: String },
    AddText {
        id: String,
        text: String,
        area: Area,
    },
    AddFile {
        id: String,
        path: String,
        area: Area,
    },
    /// An arrow from a side of one node to a side of another.
    Connect {
        id: String,
        from: (String, Side),
        to: (String, Side),
    },
}

/// A part of the file and what takes its place.
pub type Edit = (Range<usize>, String);

/// What an empty file gets before its first card.
const EMPTY: &str = "{\n\t\"nodes\":[],\n\t\"edges\":[]\n}";

#[derive(Default, Deserialize)]
#[serde(default)]
struct File<'a> {
    #[serde(borrow)]
    nodes: Option<&'a RawValue>,
    #[serde(borrow)]
    edges: Option<&'a RawValue>,
}

type Fields<'a> = HashMap<String, &'a RawValue>;

/// A list in the file.
struct List<'a> {
    key: &'static str,
    /// Where it is, with its brackets. `None` when the file has no such list.
    range: Option<Range<usize>>,
    items: Vec<(Range<usize>, Fields<'a>)>,
    added: Vec<String>,
}

/// The edits that make the changes in the file, in the order of the file. Only what changes is
/// written: other cards, their order, fields that are not known here, and spaces stay as they are. A
/// change of something that the file does not have makes no edit.
pub fn edits(source: &str, changes: &[Change]) -> Result<Vec<Edit>, ReadError> {
    if source.trim().is_empty() {
        let mut file = EMPTY.to_owned();
        for (range, text) in edits(EMPTY, changes)?.into_iter().rev() {
            file.replace_range(range, &text);
        }
        return Ok(vec![(0..source.len(), file)]);
    }
    let file: File<'_> = serde_json::from_str(source)?;
    let mut nodes = List::read("nodes", source, file.nodes)?;
    let mut edges = List::read("edges", source, file.edges)?;
    let mut edits = Vec::new();
    let mut removed = HashSet::new();
    for change in changes {
        match change {
            Change::Place { id, area } => {
                if let Some(fields) = nodes.find(id) {
                    place(source, fields, area, &mut edits);
                }
            }
            Change::Text { id, text } => {
                let value = nodes.find(id).and_then(|fields| fields.get("text"));
                if let Some(value) = value.filter(|value| read(value).as_ref() != Some(text)) {
                    edits.push((range_in(source, value), quoted(text)));
                }
            }
            Change::Remove { id } => {
                removed.insert(id.as_str());
            }
            Change::AddText { id, text, area } => {
                nodes.added.push(node(id, "text", ("text", text), area));
            }
            Change::AddFile { id, path, area } => {
                nodes.added.push(node(id, "file", ("file", path), area));
            }
            Change::Connect { id, from, to } => edges.added.push(format!(
                "{{\"id\":{},\"fromNode\":{},\"fromSide\":\"{}\",\"toNode\":{},\"toSide\":\"{}\"}}",
                quoted(id),
                quoted(&from.0),
                from.1.name(),
                quoted(&to.0),
                to.1.name(),
            )),
        }
    }
    let is_gone = |fields: &Fields<'_>, keys: &[&str]| {
        let mut ids = keys.iter().filter_map(|key| read(fields.get(*key)?));
        ids.any(|id| removed.contains(id.as_str()))
    };
    nodes.remove(|fields| is_gone(fields, &["id"]), &mut edits);
    let ends = ["id", "fromNode", "toNode"];
    edges.remove(|fields| is_gone(fields, &ends), &mut edits);
    let missing: Vec<_> = [nodes.add(source, &mut edits), edges.add(source, &mut edits)]
        .into_iter()
        .flatten()
        .collect();
    if !missing.is_empty() {
        add_lists(source, &missing, &mut edits);
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    Ok(edits)
}

impl<'a> List<'a> {
    fn read(
        key: &'static str,
        source: &str,
        list: Option<&'a RawValue>,
    ) -> Result<Self, ReadError> {
        let items: Vec<&RawValue> = match list {
            Some(list) => serde_json::from_str(list.get())?,
            None => Vec::new(),
        };
        // What is no object has no fields, and stays.
        let items = items.into_iter().map(|item| {
            let fields = serde_json::from_str(item.get()).unwrap_or_default();
            (range_in(source, item), fields)
        });
        Ok(Self {
            key,
            range: list.map(|list| range_in(source, list)),
            items: items.collect(),
            added: Vec::new(),
        })
    }

    /// The first one with the id, which is also the one that arrows lead to.
    fn find(&self, id: &str) -> Option<&Fields<'a>> {
        let mut fields = self.items.iter().map(|(_, fields)| fields);
        fields.find(|fields| fields.get("id").and_then(|value| read(value)).as_deref() == Some(id))
    }

    /// Takes items out, each with the comma that separates it from the next one.
    fn remove(&mut self, is_gone: impl Fn(&Fields<'a>) -> bool, edits: &mut Vec<Edit>) {
        let mut kept_end = None;
        let mut run: Option<usize> = None;
        for (range, fields) in &self.items {
            if is_gone(fields) {
                run = run.or(Some(range.start));
                continue;
            }
            if let Some(start) = run.take() {
                edits.push((start..range.start, String::new()));
            }
            kept_end = Some(range.end);
        }
        if let (Some(start), Some((last, _))) = (run, self.items.last()) {
            edits.push((kept_end.unwrap_or(start)..last.end, String::new()));
        }
        self.items.retain(|(_, fields)| !is_gone(fields));
    }

    /// Puts the new items behind the others, with the same spaces between them. Gives a whole list
    /// when the file has none.
    fn add(&self, source: &str, edits: &mut Vec<Edit>) -> Option<String> {
        if self.added.is_empty() {
            return None;
        }
        let Some(list) = &self.range else {
            let items = self.added.join(",\n\t\t");
            return Some(format!("\"{}\":[\n\t\t{items}\n\t]", self.key));
        };
        let Some((last, _)) = self.items.last() else {
            let items = self.added.join(",\n\t\t");
            edits.push((list.start + 1..list.end - 1, format!("\n\t\t{items}\n\t")));
            return None;
        };
        let before = match self.items.len() {
            1 => list.start + 1,
            count => self.items[count - 2].0.end,
        };
        let space = &source[before..last.start];
        let space = space.rsplit(',').next().unwrap_or(space);
        let space = if space.trim().is_empty() { space } else { "" };
        let items = self.added.iter().map(|item| format!(",{space}{item}"));
        edits.push((last.end..last.end, items.collect()));
        None
    }
}

fn add_lists(source: &str, lists: &[String], edits: &mut Vec<Edit>) {
    let Some(start) = source.find('{').map(|brace| brace + 1) else {
        return;
    };
    let is_empty = source[start..].trim_start().starts_with('}');
    let end = if is_empty { "\n" } else { "," };
    let lists = lists.join(",\n\t");
    edits.push((start..start, format!("\n\t{lists}{end}")));
}

fn place(source: &str, fields: &Fields<'_>, area: &Area, edits: &mut Vec<Edit>) {
    let places = [
        ("x", area.x),
        ("y", area.y),
        ("width", area.width.max(1.)),
        ("height", area.height.max(1.)),
    ];
    for (key, place) in places {
        let Some(value) = fields.get(key) else {
            continue;
        };
        let old: Option<f64> = serde_json::from_str(value.get()).ok();
        if old != Some(place) {
            edits.push((range_in(source, value), number(place)));
        }
    }
}

fn node(id: &str, kind: &str, (key, says): (&str, &str), area: &Area) -> String {
    format!(
        "{{\"id\":{},\"type\":\"{kind}\",\"{key}\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}}",
        quoted(id),
        quoted(says),
        number(area.x),
        number(area.y),
        number(area.width.max(1.)),
        number(area.height.max(1.)),
    )
}

/// The format has whole numbers.
fn number(value: f64) -> String {
    (value.round() as i64).to_string()
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

fn read(value: &RawValue) -> Option<String> {
    serde_json::from_str(value.get()).ok()
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }
}
