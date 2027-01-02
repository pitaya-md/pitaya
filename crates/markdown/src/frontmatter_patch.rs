use language::tr;
use std::ops::Range;

use saphyr_parser::ScalarStyle;

use crate::{
    Frontmatter, FrontmatterError, Patch, Property, Replacement, Value,
    cursor::LineBounds,
    frontmatter::{
        EntryLayout, Layout, Shape, colon_end, locate, node_properties_end, skip_blanks,
    },
    patch::Draft,
    yaml_writer::{
        Parent, push_indent, write_block, write_entry, write_flow, write_flow_entry, write_key,
    },
};

/// One change to the properties of a note.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyChange {
    /// Changes the value of a property, or adds the property after the others.
    Set { key: String, value: Value },
    /// Does nothing when the note has no such property.
    Remove { key: String },
    /// Changes the key and keeps the place and the value.
    Rename { from: String, to: String },
    /// Moves a property to `index`, together with the comment lines directly above it.
    Move { key: String, index: usize },
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PatchError {
    #[error("{}", tr!("the frontmatter cannot be read: {error}", error = .0))]
    Unreadable(#[from] FrontmatterError),
    #[error("{}", tr!("the note has no property \"{name}\"", name = .0))]
    MissingProperty(String),
    #[error("{}", tr!("the note already has a property \"{name}\"", name = .0))]
    PropertyExists(String),
    /// The property shares an anchor with others, or uses a syntax that has no safe edit.
    #[error("{}", tr!("the property \"{name}\" cannot be changed without damage to the rest of the frontmatter", name = .0))]
    Entangled(String),
}

/// Makes the smallest patch that applies `changes` in order.
///
/// Comments, blank lines, quoting, key order and every other property keep their bytes. The block
/// appears with its first property and goes away with its last one, unless it still has comments.
/// Every result is read again before it is returned, so a patch never leaves other values behind.
pub fn patch_frontmatter(source: &str, changes: &[PropertyChange]) -> Result<Patch, PatchError> {
    let bounds = locate(source);
    let end = bounds.as_ref().map_or(0, |bounds| bounds.end);
    let line_ending = match &bounds {
        Some(_) => line_ending(&source[..LineBounds::at(source, 0).next]),
        None => line_ending(source),
    };
    let mut draft = Draft::new(source, 0..end);
    for change in changes {
        let frontmatter = Frontmatter::read(draft.text());
        let properties = match &frontmatter {
            Some(frontmatter) => frontmatter.properties().map_err(Clone::clone)?,
            None => &[],
        };
        let Some(expected) = expect(properties, change)? else {
            continue;
        };
        if has_lone_carriage_return(draft.text()) {
            return Err(PatchError::Entangled(change.key().to_owned()));
        }
        let editor = Editor {
            source: draft.text(),
            line_ending,
        };
        let candidates = match &frontmatter {
            Some(frontmatter) => editor.change(frontmatter, properties, change),
            None => editor.create(change),
        };
        let keeps_empty_block = locate(&source[end..]).is_some();
        let next = candidates.into_iter().find_map(|replacements| {
            let mut next = draft.clone();
            next.replace_all(replacements);
            if is_blank_block(next.text()) && !keeps_empty_block {
                next.replace(0..next.text().len(), "");
            }
            reads_as(next.text(), &expected).then_some(next)
        });
        draft = next.ok_or_else(|| PatchError::Entangled(change.key().to_owned()))?;
    }
    Ok(draft.finish())
}

/// YAML ends a line there and Markdown does not, so an edit by lines would cut in the wrong place.
fn has_lone_carriage_return(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memchr_iter(b'\r', bytes).any(|index| bytes.get(index + 1) != Some(&b'\n'))
}

/// Adds an empty block to a note that has none.
pub fn create_frontmatter(source: &str) -> Patch {
    let mut draft = Draft::new(source, 0..0);
    if locate(source).is_none() {
        let line_ending = line_ending(source);
        draft.replace(0..0, &format!("---{line_ending}---{line_ending}"));
    }
    draft.finish()
}

/// Removes the whole block, also when its YAML cannot be read.
pub fn remove_frontmatter(source: &str) -> Patch {
    let end = locate(source).map_or(0, |bounds| bounds.end);
    let mut draft = Draft::new(source, 0..end);
    draft.replace(0..end, "");
    draft.finish()
}

impl PropertyChange {
    fn key(&self) -> &str {
        match self {
            Self::Set { key, .. } | Self::Remove { key } | Self::Move { key, .. } => key,
            Self::Rename { from, .. } => from,
        }
    }
}

type Entries = Vec<(String, Value)>;

/// The properties after a change, or nothing when they are already right.
fn expect(properties: &[Property], change: &PropertyChange) -> Result<Option<Entries>, PatchError> {
    let mut entries: Entries = properties
        .iter()
        .map(|property| (property.key.clone(), property.value.clone()))
        .collect();
    let find = |key: &str| properties.iter().position(|property| property.key == key);
    let require = |key: &str| find(key).ok_or_else(|| PatchError::MissingProperty(key.to_owned()));
    match change {
        PropertyChange::Set { key, value } => match find(key) {
            Some(index) if same_value(&entries[index].1, value) => return Ok(None),
            Some(index) => entries[index].1 = value.clone(),
            None => entries.push((key.clone(), value.clone())),
        },
        PropertyChange::Remove { key } => match find(key) {
            Some(index) => {
                entries.remove(index);
            }
            None => return Ok(None),
        },
        PropertyChange::Rename { from, to } => {
            let index = require(from)?;
            if from == to {
                return Ok(None);
            }
            if find(to).is_some() {
                return Err(PatchError::PropertyExists(to.clone()));
            }
            entries[index].0.clone_from(to);
        }
        PropertyChange::Move { key, index } => {
            let from = require(key)?;
            let to = (*index).min(entries.len() - 1);
            if from == to {
                return Ok(None);
            }
            let entry = entries.remove(from);
            entries.insert(to, entry);
        }
    }
    Ok(Some(entries))
}

fn reads_as(source: &str, expected: &Entries) -> bool {
    match Frontmatter::read(source) {
        None => expected.is_empty() && source.is_empty(),
        Some(frontmatter) => {
            frontmatter.range().end == source.len()
                && frontmatter.properties().is_ok_and(|properties| {
                    properties.len() == expected.len()
                        && properties
                            .iter()
                            .zip(expected)
                            .all(|(property, (key, value))| {
                                property.key == *key && same_value(&property.value, value)
                            })
                })
        }
    }
}

/// Compares what values mean. The order of map keys and the spelling of a number have no meaning.
fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Float(left), Value::Float(right)) => {
            left == right || (left.is_nan() && right.is_nan())
        }
        (Value::Integer(integer), Value::Float(float))
        | (Value::Float(float), Value::Integer(integer)) => *integer as f64 == *float,
        (Value::List(left), Value::List(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same_value(left, right))
        }
        (Value::Map(left), Value::Map(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, left)| {
                    find_value(right, key).is_some_and(|right| same_value(left, right))
                })
        }
        _ => left == right,
    }
}

fn find_value<'a>(entries: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn is_blank_block(source: &str) -> bool {
    locate(source).is_some_and(|bounds| source[bounds.yaml].trim().is_empty())
}

/// A key and the value after it, or a list item, with the text that it takes.
#[derive(Clone)]
struct Child<'a> {
    /// Where the key or the dash starts.
    start: usize,
    /// The end of the colon or the dash.
    marker_end: usize,
    value: &'a Value,
    range: Range<usize>,
    shape: &'a Shape,
}

/// Replacements that belong together, in any order.
type Edits = Vec<Replacement>;

/// Makes edits for one text. A method returns nothing when it knows no edit of its kind.
struct Editor<'a> {
    source: &'a str,
    line_ending: &'static str,
}

impl Editor<'_> {
    fn create(&self, change: &PropertyChange) -> Vec<Edits> {
        let PropertyChange::Set { key, value } = change else {
            return Vec::new();
        };
        let mut text = "---\n".to_owned();
        write_entry(&mut text, key, value, 0);
        text.push_str("\n---\n");
        vec![vec![self.replacement(0..0, text)]]
    }

    /// The edits that could make a change, from the smallest to the largest.
    fn change(
        &self,
        frontmatter: &Frontmatter,
        properties: &[Property],
        change: &PropertyChange,
    ) -> Vec<Edits> {
        let smallest = self.smallest_change(frontmatter, properties, change);
        let rewrite = match change {
            PropertyChange::Set { key, value } if frontmatter.braces().is_none() => properties
                .iter()
                .find(|property| property.key == *key)
                .and_then(|property| self.property(property, false))
                .map(|child| self.replace_block(&child, value, Parent::Key)),
            _ => None,
        };
        smallest.into_iter().chain(rewrite).collect()
    }

    fn property<'a>(&self, property: &'a Property, is_flow: bool) -> Option<Child<'a>> {
        self.entry(
            &property.key_range,
            &property.value,
            &property.value_range,
            &property.shape,
            is_flow,
        )
    }

    fn smallest_change(
        &self,
        frontmatter: &Frontmatter,
        properties: &[Property],
        change: &PropertyChange,
    ) -> Option<Edits> {
        let braces = frontmatter.braces();
        let is_flow = braces.is_some();
        let find = |key: &str| properties.iter().position(|property| property.key == key);
        let children = || {
            properties
                .iter()
                .map(|property| self.property(property, is_flow))
                .collect::<Option<Vec<_>>>()
        };
        match change {
            PropertyChange::Set { key, value } => {
                if let Some(index) = find(key) {
                    let child = children()?.swap_remove(index);
                    return if is_flow {
                        self.set_flow(&child, value)
                    } else {
                        Some(self.set_block(&child, value, Parent::Key))
                    };
                }
                let mut text = String::new();
                match (braces, children()?.last()) {
                    (Some(_), Some(last)) => {
                        text.push_str(", ");
                        write_flow_entry(&mut text, key, value);
                        Some(vec![self.replacement(last.range.end..last.range.end, text)])
                    }
                    (Some(braces), None) => {
                        text.push_str("{ ");
                        write_flow_entry(&mut text, key, value);
                        text.push_str(" }");
                        Some(vec![self.replacement(braces, text)])
                    }
                    (None, Some(last)) => {
                        text.push('\n');
                        write_entry(&mut text, key, value, 0);
                        let end = self.line_end(last.range.end);
                        Some(vec![self.replacement(end..end, text)])
                    }
                    (None, None) => {
                        write_entry(&mut text, key, value, 0);
                        text.push('\n');
                        let end = frontmatter.yaml_range().end;
                        Some(vec![self.replacement(end..end, text)])
                    }
                }
            }
            PropertyChange::Remove { key } => {
                let index = find(key)?;
                match braces {
                    Some(braces) if properties.len() == 1 => {
                        Some(vec![self.replacement(self.lines(braces), String::new())])
                    }
                    Some(_) => Some(self.remove_flow(&children()?, index..index + 1)),
                    None => {
                        let lines = self.removable_lines(&children()?, index);
                        Some(vec![self.replacement(lines, String::new())])
                    }
                }
            }
            PropertyChange::Rename { from, to } => {
                let range = properties[find(from)?].key_range.clone();
                let mut text = String::new();
                write_key(&mut text, to, self.quotes(&range));
                Some(vec![self.replacement(range, text)])
            }
            PropertyChange::Move { key, index } => {
                let from = find(key)?;
                let to = (*index).min(properties.len() - 1);
                if is_flow {
                    self.move_flow(&children()?, from, to)
                } else {
                    self.move_block(&children()?, from, to)
                }
            }
        }
    }

    fn replacement(&self, range: Range<usize>, text: String) -> Replacement {
        let text = if self.line_ending == "\n" {
            text
        } else {
            text.replace('\n', self.line_ending)
        };
        Replacement { range, text }
    }

    fn entry<'a>(
        &self,
        key: &Range<usize>,
        value: &'a Value,
        range: &Range<usize>,
        shape: &'a Shape,
        is_flow: bool,
    ) -> Option<Child<'a>> {
        let marker_end = match colon_end(self.source, key.end) {
            Some(end) => end,
            None if is_flow => key.end,
            None => return None,
        };
        Some(Child {
            start: key.start,
            marker_end,
            value,
            range: range.clone(),
            shape,
        })
    }

    fn entries<'a>(
        &self,
        values: &'a [(String, Value)],
        layouts: &'a [EntryLayout],
        is_flow: bool,
    ) -> Option<Vec<Child<'a>>> {
        values
            .iter()
            .zip(layouts)
            .map(|((_, value), layout)| {
                let Layout { range, shape } = &layout.value;
                self.entry(&layout.key, value, range, shape, is_flow)
            })
            .collect()
    }

    fn items<'a>(
        &self,
        values: &'a [Value],
        layouts: &'a [Layout],
        is_flow: bool,
    ) -> Option<Vec<Child<'a>>> {
        values
            .iter()
            .zip(layouts)
            .map(|(value, layout)| {
                let content = layout.range.start;
                let (start, marker_end) = if is_flow {
                    (content, content)
                } else {
                    let before = self.source[..content].trim_end_matches([' ', '\t']);
                    before
                        .strip_suffix('-')
                        .map(|text| (text.len(), before.len()))?
                };
                Some(Child {
                    start,
                    marker_end,
                    value,
                    range: layout.range.clone(),
                    shape: &layout.shape,
                })
            })
            .collect()
    }

    /// The end of the line that has `at`, without its line ending.
    fn line_end(&self, at: usize) -> usize {
        LineBounds::at(self.source, at).end
    }

    fn line_start(&self, at: usize) -> usize {
        self.source[..at].rfind('\n').map_or(0, |index| index + 1)
    }

    /// Widens a range to the whole lines that it touches.
    fn lines(&self, range: Range<usize>) -> Range<usize> {
        self.line_start(range.start)..LineBounds::at(self.source, range.end).next
    }

    /// The lines of a child, with the blank lines that the child before it would take.
    fn removable_lines(&self, children: &[Child], index: usize) -> Range<usize> {
        let lines = self.lines(children[index].extent());
        let previous = index.checked_sub(1).map(|previous| &children[previous]);
        if previous.is_some_and(|previous| self.takes_blank_lines(previous)) {
            lines.start..self.skip_blank_lines(lines.end)
        } else {
            lines
        }
    }

    fn takes_blank_lines(&self, child: &Child) -> bool {
        child.shape.takes_blank_lines(self.source, &child.range)
    }

    fn skip_blank_lines(&self, mut at: usize) -> usize {
        while at < self.source.len() {
            let line = LineBounds::at(self.source, at);
            if !line.text(self.source).trim().is_empty() {
                break;
            }
            at = line.next;
        }
        at
    }

    fn starts_line(&self, at: usize) -> bool {
        self.source[self.line_start(at)..at]
            .bytes()
            .all(|byte| byte == b' ')
    }

    fn quotes(&self, range: &Range<usize>) -> Option<ScalarStyle> {
        match self.source.as_bytes().get(range.start) {
            Some(b'"') => Some(ScalarStyle::DoubleQuoted),
            Some(b'\'') => Some(ScalarStyle::SingleQuoted),
            _ => None,
        }
    }

    fn set_block(&self, child: &Child, value: &Value, parent: Parent) -> Edits {
        self.patch_block(child, value)
            .unwrap_or_else(|| self.replace_block(child, value, parent))
    }

    /// Edits inside a collection that stays a collection of the same kind.
    fn patch_block(&self, child: &Child, value: &Value) -> Option<Edits> {
        match (child.shape, child.value, value) {
            (Shape::List { is_flow: true, .. } | Shape::Map { is_flow: true, .. }, _, _) => {
                self.patch_flow(child, value)
            }
            (Shape::List { items, .. }, Value::List(old), Value::List(new)) => {
                let children = self.items(old, items, false)?;
                self.patch_block_list(&children, new)
            }
            (Shape::Map { entries, .. }, Value::Map(old), Value::Map(new)) => {
                let children = self.entries(old, entries, false)?;
                self.patch_block_map(old, &children, new)
            }
            _ => None,
        }
    }

    fn patch_block_list(&self, children: &[Child], new: &[Value]) -> Option<Edits> {
        let ListDiff {
            paired,
            old,
            new: added,
        } = ListDiff::new(children, new)?;
        let mut replacements = Vec::new();
        for index in paired {
            let child = &children[index];
            if !same_value(child.value, &new[index]) {
                replacements.extend(self.set_block(child, &new[index], Parent::Dash));
            }
        }
        replacements.extend(self.remove_block(children, |index| old.contains(&index))?);
        if !added.is_empty() {
            let column = self.column(&children[0]);
            let texts = new[added].iter().map(|value| {
                let mut text = "-".to_owned();
                write_block(&mut text, value, column, Parent::Dash, None);
                text
            });
            replacements.push(self.insert_block(children, old.start, texts));
        }
        Some(replacements)
    }

    fn patch_block_map(
        &self,
        old: &[(String, Value)],
        children: &[Child],
        new: &[(String, Value)],
    ) -> Option<Edits> {
        if new.is_empty() {
            return None;
        }
        let column = self.column(children.first()?);
        let mut replacements =
            self.remove_block(children, |index| find_value(new, &old[index].0).is_none())?;
        let mut place = 0;
        let mut added = Vec::new();
        for (key, value) in new {
            let Some(index) = old.iter().position(|(name, _)| name == key) else {
                let mut text = String::new();
                write_entry(&mut text, key, value, column);
                added.push(text);
                continue;
            };
            if !added.is_empty() {
                replacements.push(self.insert_block(children, place, added.drain(..)));
            }
            place = index + 1;
            if !same_value(&old[index].1, value) {
                replacements.extend(self.set_block(&children[index], value, Parent::Key));
            }
        }
        if !added.is_empty() {
            replacements.push(self.insert_block(children, place, added.into_iter()));
        }
        Some(replacements)
    }

    fn column(&self, child: &Child) -> usize {
        child.start - self.line_start(child.start)
    }

    /// Removes some children, but not all of them.
    fn remove_block(
        &self,
        children: &[Child],
        is_removed: impl Fn(usize) -> bool,
    ) -> Option<Edits> {
        let first_kept = (0..children.len()).find(|index| !is_removed(*index))?;
        let mut replacements = Vec::new();
        let mut from = 0;
        if first_kept > 0 && !self.starts_line(children[0].start) {
            let leading = children[0].start..children[first_kept].start;
            replacements.push(self.replacement(leading, String::new()));
            from = first_kept;
        }
        for (index, child) in children.iter().enumerate().skip(from) {
            if is_removed(index) {
                if !self.starts_line(child.start) {
                    return None;
                }
                let lines = self.removable_lines(children, index);
                replacements.push(self.replacement(lines, String::new()));
            }
        }
        Some(replacements)
    }

    /// Adds children before the one at `index`, or after the last one.
    fn insert_block(
        &self,
        children: &[Child],
        index: usize,
        texts: impl Iterator<Item = String>,
    ) -> Replacement {
        let column = self.column(&children[0]);
        let mut output = String::new();
        let at = match index.checked_sub(1) {
            Some(previous) => {
                for text in texts {
                    output.push('\n');
                    push_indent(&mut output, column);
                    output.push_str(&text);
                }
                self.line_end(children[previous].range.end)
            }
            None if self.starts_line(children[0].start) => {
                for text in texts {
                    push_indent(&mut output, column);
                    output.push_str(&text);
                    output.push('\n');
                }
                self.line_start(children[0].start)
            }
            None => {
                for text in texts {
                    output.push_str(&text);
                    output.push('\n');
                    push_indent(&mut output, column);
                }
                children[0].start
            }
        };
        self.replacement(at..at, output)
    }

    /// Replaces the value of a child and keeps the comments on its lines.
    fn replace_block(&self, child: &Child, value: &Value, parent: Parent) -> Edits {
        let Range { start, end } = child.range;
        let style = match child.shape {
            Shape::Scalar(style) => Some(*style),
            _ => None,
        };
        let mut text = String::new();
        write_block(&mut text, value, self.column(child), parent, style);
        let line = text.find('\n').unwrap_or(text.len());
        let (head, below) = text.split_at(line);

        let marker_line_end = self.line_end(child.marker_end);
        let (old_head, old_below) = if *child.shape == Shape::Empty && start == end {
            let at = child.marker_end;
            (at..at, marker_line_end..marker_line_end)
        } else if start > marker_line_end {
            let at = child.marker_end;
            (at..at, marker_line_end..end)
        } else {
            match child.shape {
                Shape::Scalar(ScalarStyle::Literal | ScalarStyle::Folded) => {
                    let content = node_properties_end(self.source, start)
                        .map_or(start, |end| skip_blanks(self.source, end));
                    let indicators = self.source[content..marker_line_end]
                        .find([' ', '\t'])
                        .map_or(marker_line_end, |len| content + len);
                    (start..indicators, marker_line_end..end)
                }
                Shape::List { is_flow: false, .. } | Shape::Map { is_flow: false, .. }
                    if let Some(properties_end) = node_properties_end(self.source, start) =>
                {
                    (start..properties_end, marker_line_end..end)
                }
                _ => {
                    let line_end = self.line_end(end);
                    (start..end, line_end..line_end)
                }
            }
        };
        let head = if head.is_empty() {
            Replacement {
                range: child.marker_end..old_head.end,
                text: String::new(),
            }
        } else if old_head.is_empty() {
            self.replacement(old_head, head.to_owned())
        } else {
            self.replacement(old_head, head.strip_prefix(' ').unwrap_or(head).to_owned())
        };
        vec![head, self.replacement(old_below, below.to_owned())]
    }

    fn set_flow(&self, child: &Child, value: &Value) -> Option<Edits> {
        if let Some(replacements) = self.patch_flow(child, value) {
            return Some(replacements);
        }
        if *child.shape == Shape::Empty {
            return None;
        }
        let style = match child.shape {
            Shape::Scalar(style) => Some(*style),
            _ => None,
        };
        let mut text = String::new();
        write_flow(&mut text, value, style);
        Some(vec![self.replacement(child.range.clone(), text)])
    }

    fn patch_flow(&self, child: &Child, value: &Value) -> Option<Edits> {
        match (child.shape, child.value, value) {
            (Shape::List { items, .. }, Value::List(old), Value::List(new)) => {
                let children = self.items(old, items, true)?;
                self.patch_flow_list(&children, new)
            }
            (Shape::Map { entries, .. }, Value::Map(old), Value::Map(new)) => {
                let children = self.entries(old, entries, true)?;
                self.patch_flow_map(old, &children, new)
            }
            _ => None,
        }
    }

    fn patch_flow_list(&self, children: &[Child], new: &[Value]) -> Option<Edits> {
        let ListDiff {
            paired,
            old,
            new: added,
        } = ListDiff::new(children, new)?;
        let mut replacements = Vec::new();
        for index in paired {
            let child = &children[index];
            if !same_value(child.value, &new[index]) {
                replacements.extend(self.set_flow(child, &new[index])?);
            }
        }
        if !old.is_empty() {
            replacements.extend(self.remove_flow(children, old.clone()));
        }
        if !added.is_empty() {
            let texts = new[added].iter().map(|value| {
                let mut text = String::new();
                write_flow(&mut text, value, None);
                text
            });
            replacements.push(self.insert_flow(children, old.start, texts));
        }
        Some(replacements)
    }

    fn patch_flow_map(
        &self,
        old: &[(String, Value)],
        children: &[Child],
        new: &[(String, Value)],
    ) -> Option<Edits> {
        let is_kept = |index: usize| find_value(new, &old[index].0).is_some();
        if !(0..old.len()).any(is_kept) {
            return None;
        }
        let mut replacements = Vec::new();
        let mut index = 0;
        while index < old.len() {
            let run = (index..old.len())
                .take_while(|index| !is_kept(*index))
                .count();
            if run > 0 {
                replacements.extend(self.remove_flow(children, index..index + run));
            }
            index += run + 1;
        }
        let mut added = Vec::new();
        for (key, value) in new {
            match old.iter().position(|(name, _)| name == key) {
                Some(index) if same_value(&old[index].1, value) => {}
                Some(index) => replacements.extend(self.set_flow(&children[index], value)?),
                None => {
                    let mut text = String::new();
                    write_flow_entry(&mut text, key, value);
                    added.push(text);
                }
            }
        }
        if !added.is_empty() {
            replacements.push(self.insert_flow(children, children.len(), added.into_iter()));
        }
        Some(replacements)
    }

    /// Removes a run of children, but not all of them, with one comma for each.
    fn remove_flow(&self, children: &[Child], run: Range<usize>) -> Edits {
        let range = match (children.get(run.end), run.start.checked_sub(1)) {
            (None, Some(previous)) => children[previous].range.end..children[run.end - 1].range.end,
            (next, _) => {
                let end = next.map_or(children[run.end - 1].range.end, |next| next.start);
                children[run.start].start..end
            }
        };
        vec![self.replacement(range, String::new())]
    }

    fn insert_flow(
        &self,
        children: &[Child],
        index: usize,
        texts: impl Iterator<Item = String>,
    ) -> Replacement {
        let mut output = String::new();
        let at = match index.checked_sub(1) {
            Some(previous) => {
                for text in texts {
                    output.push_str(", ");
                    output.push_str(&text);
                }
                children[previous].range.end
            }
            None => {
                for text in texts {
                    output.push_str(&text);
                    output.push_str(", ");
                }
                children[0].start
            }
        };
        self.replacement(at..at, output)
    }

    fn move_block(&self, children: &[Child], from: usize, to: usize) -> Option<Edits> {
        let start = |index: usize| self.comment_start(self.line_start(children[index].start));
        let moved = start(from)..self.removable_lines(children, from).end;
        let at = if to < from {
            start(to)
        } else {
            let end = self.lines(children[to].extent()).end;
            if self.takes_blank_lines(&children[from]) {
                self.skip_blank_lines(end)
            } else {
                end
            }
        };
        Some(vec![
            Replacement {
                range: at..at,
                text: self.source[moved.clone()].to_owned(),
            },
            Replacement {
                range: moved,
                text: String::new(),
            },
        ])
    }

    /// Goes up over the comment lines that touch the line at `line_start`.
    fn comment_start(&self, line_start: usize) -> usize {
        let mut start = line_start;
        while start > 0 {
            let previous = self.line_start(start - 1);
            if !self.source[previous..start].trim_start().starts_with('#') {
                break;
            }
            start = previous;
        }
        start
    }

    fn move_flow(&self, children: &[Child], from: usize, to: usize) -> Option<Edits> {
        let mut order: Vec<_> = (0..children.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let replacements = order
            .iter()
            .enumerate()
            .filter(|(place, index)| place != *index)
            .map(|(place, index)| Replacement {
                range: children[place].extent(),
                text: self.source[children[*index].extent()].to_owned(),
            })
            .collect();
        Some(replacements)
    }
}

impl Child<'_> {
    fn extent(&self) -> Range<usize> {
        self.start..self.range.end.max(self.marker_end)
    }
}

/// The items that a new list changes, between the ones that both lists start and end with.
struct ListDiff {
    /// Items that change in place.
    paired: Range<usize>,
    /// Old items without a new one.
    old: Range<usize>,
    /// New items without an old one.
    new: Range<usize>,
}

impl ListDiff {
    /// Returns nothing when one of the lists is empty, because the collection then has no item to
    /// write next to.
    fn new(children: &[Child], new: &[Value]) -> Option<Self> {
        if children.is_empty() || new.is_empty() {
            return None;
        }
        let shortest = children.len().min(new.len());
        let prefix = children
            .iter()
            .zip(new)
            .take_while(|(child, value)| same_value(child.value, value))
            .count();
        let suffix = children
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(shortest - prefix)
            .take_while(|(child, value)| same_value(child.value, value))
            .count();
        let split = shortest - suffix;
        Some(Self {
            paired: prefix..split,
            old: split..children.len() - suffix,
            new: split..new.len() - suffix,
        })
    }
}
