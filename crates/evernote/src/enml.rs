//! Writes the text of a note as Markdown.

use std::collections::{BTreeSet, HashSet};

use html_markdown::{
    Page,
    blocks::{Block, Kind, code_of, item_of},
    checkbox,
    dom::Node,
    inline::{Line, Place, Style},
    markdown_with,
};
use import::Links;
use jiff::{Timestamp, tz::TimeZone};
use quick_xml::{Reader, events::Event};

use crate::{
    Finding, Source,
    note::{Hash, Note, Resource, Task},
    source::hex,
};

/// The Markdown of `content`, which is that of `note`, and what is different in it.
pub(crate) fn markdown(
    source: &Source,
    links: Links<'_>,
    note: &Note,
    content: &str,
) -> (String, BTreeSet<Finding>) {
    let mut writer = Writer {
        source,
        links,
        note,
        shown: HashSet::new(),
        groups: HashSet::new(),
        findings: BTreeSet::new(),
    };
    let mut text = markdown_with(html_of(content).as_bytes(), &mut writer);
    let mut add = |more: String| {
        if !more.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&more);
        }
    };
    // Nothing that a note has gets lost when its text does not show it.
    let groups: Vec<_> = note.tasks.iter().map(|task| &*task.group).collect();
    for group in groups {
        if writer.groups.insert(group.to_owned()) {
            let tasks = writer.tasks(group);
            let tasks = tasks.iter().map(|task| &*task.text).collect::<Vec<_>>();
            add(tasks.join("\n"));
        }
    }
    for resource in &note.resources {
        if !writer.shown.contains(&resource.hash) {
            add(writer.attachment(resource, None));
        }
    }
    (text, writer.findings)
}

struct Writer<'a> {
    source: &'a Source,
    links: Links<'a>,
    note: &'a Note,
    shown: HashSet<Hash>,
    groups: HashSet<String>,
    findings: BTreeSet<Finding>,
}

impl Page for Writer<'_> {
    const HAS_LINES: bool = true;

    fn blocks(&mut self, node: Node<'_>) -> Option<Vec<Block>> {
        if node.name() != "div" {
            return None;
        }
        let css = Css::of(node);
        if css.is_on("--en-codeblock") || css.is_on("-en-codeblock") {
            return Some(vec![code_of(&lines_of(node), "")]);
        }
        if css.is_on("--en-task-group") {
            let group = css.value("--en-id").unwrap_or_default();
            self.groups.insert(group.to_owned());
            return Some(self.tasks(group));
        }
        None
    }

    fn inline(&mut self, node: Node<'_>) -> Option<String> {
        match node.name() {
            "en-todo" => Some(checkbox(node.attribute("checked") == Some("true")).to_owned()),
            "en-media" => {
                let hash = node.attribute("hash").unwrap_or_default().to_lowercase();
                let mut resources = self.note.resources.iter();
                let Some(resource) = resources.find(|resource| hex(&resource.hash) == hash) else {
                    self.findings.insert(Finding::MissingFile);
                    return Some(String::new());
                };
                self.shown.insert(resource.hash);
                let width = node
                    .attribute("width")
                    .map(|width| width.trim_end_matches("px"));
                Some(self.attachment(resource, width.and_then(|width| width.parse().ok())))
            }
            "en-crypt" => {
                self.findings.insert(Finding::Encrypted);
                Some("*Encrypted text, which stays in Evernote*".to_owned())
            }
            "a" => {
                let address = node.attribute("href")?.trim();
                if !is_note_link(address) {
                    return None;
                }
                let title = node.text().split_whitespace().collect::<Vec<_>>().join(" ");
                let note = self.source.titles.get(&title).and_then(Option::as_ref);
                if note.is_none() {
                    self.findings.insert(Finding::LostLink);
                }
                Some(self.links.to(note?, &title))
            }
            _ => None,
        }
    }

    fn style(&mut self, node: Node<'_>, mut style: Style) -> Style {
        let css = Css::of(node);
        for (name, value) in css.0 {
            match name {
                "font-weight" => {
                    let is_heavy = value.parse().is_ok_and(|weight: u32| weight >= 600);
                    style.strong |= is_heavy || value.starts_with("bold");
                }
                "font-style" => style.emphasis |= value == "italic",
                "text-decoration" | "text-decoration-line" => {
                    style.underline |= value.contains("underline");
                    style.strike |= value.contains("line-through");
                }
                "--en-highlight" => style.highlight = true,
                "-evernote-highlight" => style.highlight |= value == "true",
                "color" if matches!(node.name(), "span" | "font") => {
                    self.findings.insert(Finding::TextColor);
                }
                _ => {}
            }
        }
        // The app gives every link this line, and Markdown does it too.
        if node.name() == "a" {
            style.underline = false;
        }
        style
    }

    fn is_done(&mut self, node: Node<'_>) -> Option<bool> {
        Css::of(node)
            .value("--en-checked")
            .map(|value| value == "true")
    }
}

impl Writer<'_> {
    fn attachment(&mut self, resource: &Resource, width: Option<u32>) -> String {
        let Some(path) = self.source.attachments.get(&resource.hash) else {
            self.findings.insert(Finding::MissingFile);
            return String::new();
        };
        let links = self.links;
        if resource.kind.starts_with("image/") {
            return links.picture(path, width.filter(|width| *width > 0));
        }
        let is_shown = ["audio/", "video/", "application/pdf"];
        if is_shown.iter().any(|kind| resource.kind.starts_with(kind)) {
            return links.picture(path, None);
        }
        links.to(path, resource.name.as_deref().unwrap_or_default())
    }

    fn tasks(&mut self, group: &str) -> Vec<Block> {
        let tasks = self.note.tasks.iter();
        let mut tasks: Vec<_> = tasks.filter(|task| task.group == group).collect();
        tasks.sort_by(|one, other| one.weight.cmp(&other.weight));
        if tasks.iter().any(|task| task.repeats) {
            self.findings.insert(Finding::Repeat);
        }
        tasks.into_iter().map(item).collect()
    }
}

/// A task with its dates as Pitaya writes them.
fn item(task: &Task) -> Block {
    let zone = task.time_zone();
    let day = |time: Timestamp| time.to_zoned(zone.clone()).strftime("%Y-%m-%d").to_string();
    let hour = |time: Timestamp| time.to_zoned(zone.clone()).strftime("%H:%M").to_string();
    let mut title = Line::default();
    title.text(Style::default(), &task.title);
    let mut text = format!("{}{}", checkbox(task.is_done), title.markdown(Place::Line));
    if let Some(due) = task.due {
        text.push_str(&format!(" 📅 {}", day(due)));
        if task.due_has_hour {
            text.push_str(&format!(" {}", hour(due)));
        }
    }
    if let Some(reminder) = task.reminder {
        text.push_str(&format!(" ⏰ {} {}", day(reminder), hour(reminder)));
    }
    if let Some(done) = task.done {
        text.push_str(&format!(" ✅ {}", day(done)));
    }
    item_of(&[Block::new(Kind::Paragraph, text)], "- ")
}

/// The day of a time where the person is.
pub(crate) fn day(time: Timestamp) -> String {
    let day = time.to_zoned(TimeZone::system());
    day.strftime("%Y-%m-%d").to_string()
}

/// Whether an address leads to a note of Evernote, in its app or on its site.
fn is_note_link(address: &str) -> bool {
    let is_web = address.starts_with("https://www.evernote.com/shard/") && address.contains("/nl/");
    address.starts_with("evernote://") || is_web
}

/// The lines of a block of code.
fn lines_of(node: Node<'_>) -> String {
    let mut text = String::new();
    for node in node.walk() {
        let is_line = node.name() == "div" && !text.is_empty() && !text.ends_with('\n');
        if is_line || node.name() == "br" {
            text.push('\n');
        }
        text.push_str(node.own_text().unwrap_or_default());
    }
    text.replace('\u{a0}', " ")
}

/// What the attribute `style` of an element says.
struct Css<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Css<'a> {
    fn of(node: Node<'a>) -> Self {
        let style = node.attribute("style").unwrap_or_default();
        let parts = style.split(';').filter_map(|part| part.split_once(':'));
        Self(
            parts
                .map(|(name, value)| (name.trim(), value.trim()))
                .collect(),
        )
    }

    fn value(&self, name: &str) -> Option<&'a str> {
        let mut parts = self.0.iter();
        parts.find(|(own, _)| *own == name).map(|(_, value)| *value)
    }

    fn is_on(&self, name: &str) -> bool {
        self.value(name) == Some("true")
    }
}

/// An element such as `<en-media/>` ends by itself in the XML of Evernote, and never in HTML. Elements
/// deeper than any person makes them leave only their text, because a page of HTML takes longer the
/// deeper it is.
fn html_of(content: &str) -> String {
    const DEEPEST: usize = 256;
    const NEVER_CLOSED: [&str; 6] = ["br", "col", "hr", "img", "input", "wbr"];
    let mut html = String::with_capacity(content.len() + content.len() / 16);
    let mut reader = Reader::from_str(content);
    let config = reader.config_mut();
    config.allow_dangling_amp = true;
    config.allow_unmatched_ends = true;
    config.check_end_names = false;
    let (mut done, mut depth) = (0, 0_usize);
    loop {
        let event = reader.read_event();
        let end = usize::try_from(reader.buffer_position()).unwrap_or(content.len());
        match event {
            Ok(Event::Empty(element)) => {
                let (name, whole) = (element.name(), &*element);
                let name = name.as_ref();
                html.push_str(&format!("<{}>", whole.trim_end()));
                if !NEVER_CLOSED.contains(&name) {
                    html.push_str(&format!("</{name}>"));
                }
            }
            Ok(Event::Decl(_) | Event::DocType(_) | Event::PI(_) | Event::Comment(_)) => {}
            Ok(Event::Eof) => break,
            Ok(Event::Start(_)) if depth >= DEEPEST => depth += 1,
            Ok(Event::End(_)) if depth > DEEPEST => depth -= 1,
            Ok(event) if matches!(event, Event::Start(_) | Event::End(_)) => {
                depth = match event {
                    Event::Start(_) => depth + 1,
                    _ => depth.saturating_sub(1),
                };
                html.push_str(content.get(done..end).unwrap_or_default());
            }
            Ok(_) => html.push_str(content.get(done..end).unwrap_or_default()),
            Err(_) => {
                // A browser reads what is not XML too.
                html.push_str(content.get(done..).unwrap_or_default());
                break;
            }
        }
        done = end;
    }
    html
}
