//! Reads the pages of an export as Markdown, and turns them into notes.

use import::{Findings, Fitted};
use markdown::{
    Block as Parsed, BlockKind, Document, Inline, InlineKind, Link, LinkTarget, Patch, PatchError,
    PropertyChange, Replacement, Section, Value,
};
use notes_index::IncomingLinks;
use vault::VaultPath;

use crate::{
    Finding, Source,
    callout::callout,
    column::{Reading, words},
    convert::{DEEPEST, about, missed, with_properties},
    csv::Table,
    database::Database,
    date::Stamp,
    deduce,
    links::Links,
    number::number,
    report::settings,
    source::SourceFile,
};
use html_markdown::blocks::{Block, Kind as BlockType, prefixed};

const LONGEST_ICON: usize = 32;

/// What a page says before its text.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Head {
    pub title: Option<String>,
    /// The properties that are not empty, by the names of their columns.
    pub values: Vec<(String, String)>,
    /// Where the text starts in what [`text_of`] gives.
    pub body: usize,
}

pub(crate) fn text_of(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// The text up to the end of its first line, and where the next one starts.
fn first_line(text: &str) -> (&str, usize) {
    match text.find('\n') {
        Some(end) => (&text[..end], end + 1),
        None => (text, text.len()),
    }
}

fn after_blank_lines(text: &str, mut at: usize) -> usize {
    while at < text.len() {
        let (line, next) = first_line(&text[at..]);
        if !line.trim().is_empty() {
            break;
        }
        at += next;
    }
    at
}

impl Head {
    /// `table` is that of the database which the page is a row of. Only the lines right below the
    /// title are properties, and only with the name of a column that is not empty in that row.
    pub(crate) fn read(text: &str, table: Option<&Table>) -> Self {
        let mut head = Self::default();
        let (line, next) = first_line(text);
        if let Some(title) = line
            .strip_prefix('#')
            .filter(|title| title.is_empty() || title.starts_with(' '))
        {
            head.title = Some(words(title)).filter(|title| !title.is_empty());
            head.body = after_blank_lines(text, next);
        }
        let Some(table) = table else {
            return head;
        };
        let rows: Vec<_> = table
            .rows_of(head.title.as_deref().unwrap_or_default())
            .collect();
        let mut columns: Vec<_> = table.columns.iter().enumerate().collect();
        columns.retain(|(index, name)| {
            let has_value = |row: &&[String]| !row[index + 1].is_empty();
            !name.is_empty() && (rows.is_empty() || rows.iter().any(has_value))
        });
        // The name of one column can be the start of another.
        columns.sort_by_key(|(_, name)| std::cmp::Reverse(name.len()));
        let property = |columns: &[(usize, &String)], text: &str| {
            columns.iter().enumerate().find_map(|(place, (_, name))| {
                let rest = text.strip_prefix(&***name)?.strip_prefix(':')?;
                let is_empty = rest.is_empty() || rest.starts_with('\n');
                let rest = rest.strip_prefix(' ').or(is_empty.then_some(rest))?;
                Some((place, text.len() - rest.len()))
            })
        };
        let mut at = head.body;
        while let Some((place, start)) = property(&columns, &text[at..]) {
            let (index, name) = columns.remove(place);
            at += start;
            let value = &text[at..];
            // A value can have empty lines, or lines that look like a property. Its row tells.
            let known = rows.iter().filter_map(|row| {
                let cell = &row[index + 1];
                let rest = value.strip_prefix(&**cell).filter(|_| !cell.is_empty())?;
                first_line(rest).0.trim().is_empty().then_some(cell.len())
            });
            let end = known.max().unwrap_or_else(|| {
                let (line, mut next) = first_line(value);
                let mut end = line.len();
                while next < value.len() {
                    let (line, after) = first_line(&value[next..]);
                    if line.trim().is_empty() || property(&columns, &value[next..]).is_some() {
                        break;
                    }
                    end = next + line.len();
                    next += after;
                }
                end
            });
            let own = value[..end].trim();
            if !own.is_empty() {
                head.values.push((words(name), own.to_owned()));
            }
            at += end;
            at += first_line(&text[at..]).1;
        }
        head.body = after_blank_lines(text, at);
        head
    }
}

/// Writes the page `file`, which has `bytes`.
pub(crate) fn note(
    source: &Source,
    links: &IncomingLinks,
    folder: &VaultPath,
    file: &SourceFile,
    bytes: &[u8],
    fitted: &[Vec<Fitted>],
) -> Result<(String, Findings<Finding>), PatchError> {
    let text = text_of(bytes);
    let head = file.head.as_ref();
    let body = text.get(head.map_or(0, |head| head.body)..);
    let mut page = Page {
        source,
        links: Links { links, folder },
        file,
        findings: Findings::default(),
        depth: 0,
    };
    let text = page.callouts(body.unwrap_or_default());
    let mut text = page.with_links(&text).trim_end().to_owned();
    if !text.is_empty() {
        text.push('\n');
    }
    let mut changes = about(None, file.title.as_deref());
    let of = |index: usize| Some((source.databases.get(index)?, fitted.get(index)?));
    if let Some((database, fitted)) = file.database.and_then(of) {
        changes.extend(page.properties(database, fitted));
    }
    let is_own = |database: &Database| database.note.as_ref() == Some(&file.path);
    let own = source.databases.iter().position(is_own).and_then(of);
    if let Some((database, fitted)) = own {
        changes.push(settings(database, fitted).change());
    }
    Ok((with_properties(text, &changes)?, page.findings))
}

struct Page<'a> {
    source: &'a Source,
    links: Links<'a>,
    file: &'a SourceFile,
    findings: Findings<Finding>,
    depth: usize,
}

/// The fence that `line` opens: its character and its length.
fn fence(line: &str) -> Option<(char, usize)> {
    let line = line.trim_start();
    let mark = line.chars().next().filter(|mark| "`~".contains(*mark))?;
    let length = line.chars().take_while(|next| *next == mark).count();
    (length >= 3).then_some((mark, length))
}

/// Tells for each line whether it is inside of a block of code, with its fences.
fn code_lines(lines: &[&str]) -> Vec<bool> {
    let mut open: Option<(char, usize)> = None;
    let is_code = lines.iter().map(|line| match (open, fence(line)) {
        (None, None) => false,
        (None, opened) => {
            open = opened;
            true
        }
        (Some((mark, length)), found) => {
            let is_end = found.is_some_and(|(other, count)| other == mark && count >= length)
                && line.trim().chars().all(|character| character == mark);
            if is_end {
                open = None;
            }
            true
        }
    });
    is_code.collect()
}

/// For each line that opens an `<aside>`, the line that closes it.
fn asides(lines: &[&str]) -> Vec<Option<usize>> {
    let mut ends = vec![None; lines.len()];
    let mut open = Vec::new();
    for (index, is_code) in code_lines(lines).into_iter().enumerate() {
        match lines[index].trim() {
            "<aside>" if !is_code => open.push(index),
            "</aside>" if !is_code => {
                if let Some(start) = open.pop() {
                    ends[start] = Some(index);
                }
            }
            _ => {}
        }
    }
    ends
}

impl Page<'_> {
    /// Notion writes a callout as an `<aside>`.
    fn callouts(&mut self, text: &str) -> String {
        if self.depth >= DEEPEST {
            return text.to_owned();
        }
        let lines: Vec<_> = text.split('\n').collect();
        let ends = asides(&lines);
        let mut written: Vec<String> = Vec::new();
        let mut index = 0;
        while let Some(line) = lines.get(index) {
            let Some(end) = ends[index] else {
                written.push((*line).to_owned());
                index += 1;
                continue;
            };
            let indent = &line[..line.len() - line.trim_start().len()];
            let inside = lines[index + 1..end]
                .iter()
                .map(|line| line.strip_prefix(indent).unwrap_or(line.trim_start()));
            let inside = inside.collect::<Vec<_>>().join("\n");
            self.depth += 1;
            let inside = self.callouts(inside.trim());
            self.depth -= 1;
            let callout = self.callout(inside.trim());
            // What stands right below a quote would become a part of it.
            let is_blank = |line: Option<&&str>| line.is_none_or(|line| line.trim().is_empty());
            if written.last().is_some_and(|line| !line.trim().is_empty()) {
                written.push(String::new());
            }
            written.push(prefixed(&callout, indent));
            if !is_blank(lines.get(end + 1)) {
                written.push(String::new());
            }
            index = end + 1;
        }
        written.join("\n")
    }

    fn callout(&mut self, text: &str) -> String {
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let is_icon = first.len() <= LONGEST_ICON
            && first.chars().next().is_some_and(|c| !c.is_ascii())
            && !first.chars().any(char::is_alphanumeric);
        let (icon, text) = match is_icon {
            true => (Some(first), rest.trim_start()),
            false => (None, text),
        };
        let text = match text.split_once("/>") {
            Some((picture, rest)) if picture.starts_with("<img ") => {
                self.findings
                    .add(Finding::Icon, self.file.path.as_str().to_owned());
                rest.trim_start()
            }
            _ => text,
        };
        let (title, rest) = text.split_once("\n\n").unwrap_or((text, ""));
        let is_other = title.starts_with(['#', '>', '-', '*', '|', '`', '~', '!', '$', '<'])
            || title.starts_with(|c: char| c.is_ascii_digit());
        let blocks = match is_other && !title.starts_with("**") {
            true => vec![Block::new(BlockType::Other, text.to_owned())],
            false => vec![
                Block::new(BlockType::Paragraph, title.to_owned()),
                Block::new(BlockType::Other, rest.trim().to_owned()),
            ],
        };
        let blocks: Vec<_> = blocks
            .into_iter()
            .filter(|block| !block.text.is_empty())
            .collect();
        callout(icon, &blocks).text
    }

    /// Leads the links of `text` to the new notes and files. Code is not read as links.
    fn with_links(&mut self, text: &str) -> String {
        let Ok(document) = Document::parse(text) else {
            return text.to_owned();
        };
        let mut changes = Vec::new();
        for section in document.sections() {
            for block in section.blocks() {
                self.add_links(text, section, block, &mut changes);
            }
        }
        changes.sort_by_key(|change| change.range.start);
        match Patch::new(changes) {
            Some(patch) => patch.apply(text),
            None => text.to_owned(),
        }
    }

    fn add_links<'t>(
        &mut self,
        text: &str,
        section: Section<'t>,
        block: &'t Parsed,
        changes: &mut Vec<Replacement>,
    ) {
        let is_cell = matches!(block.kind, BlockKind::Table(_));
        let mut left: Vec<&Inline> = block.inlines().collect();
        while let Some(inline) = left.pop() {
            let (link, is_picture) = match &inline.kind {
                InlineKind::Link(link) => (link, false),
                InlineKind::Image(link) => (link, true),
                kind => {
                    left.extend(kind.children());
                    continue;
                }
            };
            match self.link(text, section, link, is_picture) {
                Some(link) => changes.push(Replacement {
                    range: section.resolve(inline.span),
                    text: if is_cell {
                        link.replace('|', "\\|")
                    } else {
                        link
                    },
                }),
                // A picture can be a link too.
                None => left.extend(&link.children),
            }
        }
        for (section, child) in section.children(block) {
            self.add_links(text, section, child, changes);
        }
    }

    fn link(
        &mut self,
        text: &str,
        section: Section<'_>,
        link: &Link,
        is_picture: bool,
    ) -> Option<String> {
        let LinkTarget::Inline { destination, .. } = link.target else {
            return None;
        };
        let address = markdown::unescape(&text[section.resolve(destination)]).into_owned();
        let label = section.resolve(link.opening).end..section.resolve(link.closing).start;
        let label = markdown::unescape(&text[label]).into_owned();
        if let Some(note) = self.source.table_at(self.file, &address) {
            return Some(self.links.to(note, &label));
        }
        if let Some(target) = self.source.follow(self.file, &address) {
            return Some(match is_picture {
                true => self.links.picture(&target.path, None),
                // The address of a page in Notion says nothing here.
                false if label.contains("://") => self.links.to(&target.path, ""),
                false => self.links.to(&target.path, &label),
            });
        }
        let is_elsewhere = address.is_empty() || address.starts_with('#') || has_scheme(&address);
        (!is_elsewhere).then(|| {
            self.findings
                .add(Finding::MissingFile, missed(&address, self.file));
            label
        })
    }

    fn properties(&mut self, database: &Database, fitted: &[Fitted]) -> Vec<PropertyChange> {
        let mut changes = Vec::new();
        let mut set = |fitted: &Fitted, value: Option<Value>| {
            let key = fitted.key.clone();
            changes.extend(value.map(|value| PropertyChange::Set { key, value }));
        };
        let values = self.file.head.iter().flat_map(|head| &head.values);
        let mut fitted = fitted.iter();
        for column in &database.columns {
            let mut places = fitted.by_ref().take(column.width());
            let (Some(own), whole) = (places.next(), places.next()) else {
                break;
            };
            let Some((_, text)) = values.clone().find(|(name, _)| *name == column.name) else {
                continue;
            };
            let stamp = match column.reading {
                Reading::Date(order) => Stamp::read(text, None, None).map(|stamp| (stamp, order)),
                _ => None,
            };
            let value = match (column.reading, stamp) {
                (Reading::Number, _) => number(text).map(|(number, _)| number),
                (Reading::Checkbox, _) => Some(Value::Bool(text == "Yes")),
                (Reading::Links, _) => Some(Value::List(self.linked(text))),
                (Reading::Date(_), Some((stamp, order))) => stamp.day(order).map(Value::String),
                _ => Some(Value::String(text.clone())),
            };
            set(own, value);
            if let (Some(whole), Some((stamp, _))) = (whole, stamp) {
                set(whole, stamp.has_more.then(|| Value::String(text.clone())));
            }
        }
        changes
    }

    fn linked(&self, text: &str) -> Vec<Value> {
        let links = deduce::links(text, |link| self.source.follow(self.file, link));
        let links = links.into_iter().flatten().map(|(label, _, target)| {
            let label = if target.title.is_some() { &*label } else { "" };
            Value::String(self.links.to(&target.path, label))
        });
        let links: Vec<_> = links.collect();
        match links.is_empty() {
            true => vec![Value::String(text.to_owned())],
            false => links,
        }
    }
}

fn has_scheme(address: &str) -> bool {
    let Some((scheme, _)) = address.split_once(':') else {
        return false;
    };
    let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte);
    !scheme.is_empty() && scheme.bytes().all(is_letter)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn read(row: &str, text: &str) -> (Vec<(String, String)>, String) {
        let all = format!("Name,Due,Due: day,Note\n{row}\n");
        let table = Table::read("Tasks 15900000000000000000000000000001", &all, None).unwrap();
        let head = Head::read(text, Some(&table));
        (head.values, text[head.body..].to_owned())
    }

    fn values(values: &[(&str, &str)]) -> Vec<(String, String)> {
        let own = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        values.iter().map(own).collect()
    }

    #[test]
    fn only_the_lines_below_the_title_are_properties() {
        let (found, body) = read(
            "A: b,1,2,x",
            "# A: b\n\nDue: day: 2\nDue: 1\nNote: x\n\nNote: y",
        );
        assert_eq!(
            found,
            values(&[("Due: day", "2"), ("Due", "1"), ("Note", "x")])
        );
        assert_eq!(body, "Note: y");

        // The row has no note, so the line is the text of the page.
        let (found, body) = read("A,1,,", "# A\n\nDue: 1\n\nNote: y");
        assert_eq!((found, &*body), (values(&[("Due", "1")]), "Note: y"));
        let (found, body) = read("A,,,", "# A\n\nNote: y");
        assert_eq!((found, &*body), (Vec::new(), "Note: y"));
    }

    #[test]
    fn a_value_keeps_all_of_its_lines() {
        let text = "# A\n\nNote: one\n\nDue: two\nthree\nDue: 1\n\nText";
        let (found, body) = read("A,1,,\"one\n\nDue: two\nthree\"", text);
        let expected = values(&[("Note", "one\n\nDue: two\nthree"), ("Due", "1")]);
        assert_eq!((found, &*body), (expected, "Text"));

        // Where the row does not tell, an empty line ends it, and the rest stays in the page.
        let (found, body) = read("A,1,,other", "# A\n\nNote: *one*\ntwo\n\nthree\nDue: 1");
        let expected = values(&[("Note", "*one*\ntwo")]);
        assert_eq!((found, &*body), (expected, "three\nDue: 1"));
    }
}
