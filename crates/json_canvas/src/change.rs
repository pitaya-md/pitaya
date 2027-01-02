use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use serde_json::{Value, value::RawValue};

use crate::{Area, Color, Preset, ReadError, Side, cards::range_in, read::color_of};

/// What a person does to a canvas.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Moves a node, or gives it another size.
    Place { id: String, area: Area },
    /// Another text in a card with text.
    Text { id: String, text: String },
    /// Another color of a node or an arrow, or none.
    Color { id: String, color: Option<Color> },
    /// The name of a group or the text of an arrow. None when it is empty.
    Label { id: String, label: String },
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
    /// A group, which goes below everything else.
    AddGroup { id: String, area: Area },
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

type Fields<'a> = HashMap<String, &'a RawValue>;

/// A list in the file.
struct List<'a> {
    key: &'static str,
    /// Where it is, with its brackets. `None` when the file has no such list.
    range: Option<Range<usize>>,
    items: Vec<(Range<usize>, Fields<'a>)>,
    added: Vec<String>,
    /// New items that go in front of the others.
    below: Vec<String>,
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
    let file: Fields<'_> = serde_json::from_str(source)?;
    let mut nodes = List::read("nodes", source, &file)?;
    let mut edges = List::read("edges", source, &file)?;
    let mut edits = Vec::new();
    let mut removed = HashSet::new();
    for change in changes {
        match change {
            Change::Place { id, area } => {
                if let Some((_, fields)) = nodes.find(id) {
                    place(source, fields, area, &mut edits);
                }
            }
            Change::Text { id, text } => {
                let value = nodes.find(id).and_then(|(_, fields)| fields.get("text"));
                if let Some(value) = value.filter(|value| read(value).as_ref() != Some(text)) {
                    edits.push((range_in(source, value), quoted(text)));
                }
            }
            Change::Color { id, color } => {
                let item = nodes.find(id).or_else(|| edges.find(id));
                let item = item.filter(|(_, fields)| {
                    let old = fields.get("color").and_then(|value| read(value));
                    old.as_deref().and_then(color_of) != *color
                });
                if let Some((range, fields)) = item {
                    let color = color.map(|color| quoted(&color.name()));
                    set(source, range, fields, "color", color, &mut edits);
                }
            }
            Change::Label { id, label } => {
                let item = nodes.find(id).or_else(|| edges.find(id));
                let item = item.filter(|(_, fields)| {
                    let old = fields.get("label").and_then(|value| read(value));
                    old.unwrap_or_default() != *label
                });
                if let Some((range, fields)) = item {
                    let label = (!label.is_empty()).then(|| quoted(label));
                    set(source, range, fields, "label", label, &mut edits);
                }
            }
            Change::Remove { id } => {
                removed.insert(id.as_str());
            }
            Change::AddText { id, text, area } => {
                nodes
                    .added
                    .push(node(id, "text", Some(("text", text)), area));
            }
            Change::AddFile { id, path, area } => {
                nodes
                    .added
                    .push(node(id, "file", Some(("file", path)), area));
            }
            Change::AddGroup { id, area } => {
                nodes.below.push(node(id, "group", None, area));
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
    fn read(key: &'static str, source: &str, file: &Fields<'a>) -> Result<Self, ReadError> {
        let list = file.get(key).copied();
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
            below: Vec::new(),
        })
    }

    /// The first one with the id, which is also the one that arrows lead to.
    fn find(&self, id: &str) -> Option<&(Range<usize>, Fields<'a>)> {
        let mut items = self.items.iter();
        items.find(|(_, fields)| {
            fields.get("id").and_then(|value| read(value)).as_deref() == Some(id)
        })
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

    /// Puts the new items beside the others, with the same spaces between them. Gives a whole list
    /// when the file has none.
    fn add(&self, source: &str, edits: &mut Vec<Edit>) -> Option<String> {
        let new: Vec<_> = self.below.iter().chain(&self.added).cloned().collect();
        if new.is_empty() {
            return None;
        }
        let Some(list) = &self.range else {
            let items = new.join(",\n\t\t");
            return Some(format!("\"{}\":[\n\t\t{items}\n\t]", self.key));
        };
        let (Some((first, _)), Some((last, _))) = (self.items.first(), self.items.last()) else {
            let items = new.join(",\n\t\t");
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
        let items = self.below.iter().map(|item| format!("{item},{space}"));
        edits.push((first.start..first.start, items.collect()));
        edits.retain(|(range, text)| !(range.is_empty() && text.is_empty()));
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

/// Writes, changes or takes away one field of an object. `value` is JSON.
fn set(
    source: &str,
    object: &Range<usize>,
    fields: &Fields<'_>,
    key: &str,
    value: Option<String>,
    edits: &mut Vec<Edit>,
) {
    let old = fields.get(key).map(|old| range_in(source, old));
    match (old, value) {
        (Some(old), Some(value)) => edits.push((old, value)),
        (Some(old), None) => edits.push((field_around(source, old), String::new())),
        (None, Some(value)) => {
            let inside = &source[object.start + 1..object.end - 1];
            let end = object.start + 1 + inside.trim_end().len();
            // The new field gets the spaces of the first one.
            let space = &inside[..inside.len() - inside.trim_start().len()];
            let values = fields.values().map(|value| range_in(source, value).start);
            let first = values
                .min()
                .map_or("", |first| &source[object.start..first]);
            let gap = &first[first.trim_end().len()..];
            edits.push((end..end, format!(",{space}\"{key}\":{gap}{value}")));
        }
        (None, None) => {}
    }
}

/// A field with its key, and with the comma that separates it from the others.
fn field_around(source: &str, value: Range<usize>) -> Range<usize> {
    let before = source[..value.start].trim_end().trim_end_matches(':');
    let key = before.trim_end().trim_end_matches('"');
    let start = key.rfind('"').unwrap_or(key.len());
    if let Some(others) = source[..start].trim_end().strip_suffix(',') {
        return others.len()..value.end;
    }
    let after = &source[value.end..];
    let rest = after.trim_start();
    let rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    start..source.len() - rest.len()
}

fn node(id: &str, kind: &str, says: Option<(&str, &str)>, area: &Area) -> String {
    let says = says.map(|(key, says)| format!(",\"{key}\":{}", quoted(says)));
    format!(
        "{{\"id\":{},\"type\":\"{kind}\"{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}}",
        quoted(id),
        says.unwrap_or_default(),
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

impl Color {
    /// As the format writes it.
    fn name(self) -> String {
        let preset = match self {
            Self::Rgb([red, green, blue]) => return format!("#{red:02x}{green:02x}{blue:02x}"),
            Self::Preset(preset) => preset,
        };
        let number = match preset {
            Preset::Red => "1",
            Preset::Orange => "2",
            Preset::Yellow => "3",
            Preset::Green => "4",
            Preset::Cyan => "5",
            Preset::Purple => "6",
        };
        number.to_owned()
    }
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
