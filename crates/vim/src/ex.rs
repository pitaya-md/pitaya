//! Commands that are typed after `:`.

use editor::{Edit, FindOptions, FindQuery, Selection};
use gpui::{Action, App, Context, Global, SharedString, Window};
use language::tr;
use std::{ops::Range, rc::Rc};

use crate::{
    Ends, Mode, Vim,
    command::{Command, Operator, Target, Verb},
    mappings::{MapCommand, parse_keys},
    registers::{Search, Shared, shared},
    text::Text,
};

/// A command of the app that can be typed after `:`.
#[derive(Debug)]
pub struct ExCommand {
    /// One word, such as `write`.
    pub name: SharedString,
    /// What people call it.
    pub label: SharedString,
    /// What it does, in order.
    pub actions: Vec<Box<dyn Action>>,
}

/// The commands of the app, asked for each time that somebody types `:`.
#[derive(Clone)]
pub struct ExCommands(Rc<List>);

type List = dyn Fn(&App) -> Vec<ExCommand>;

impl Global for ExCommands {}

impl ExCommands {
    pub fn set(commands: impl Fn(&App) -> Vec<ExCommand> + 'static, cx: &mut App) {
        cx.set_global(Self(Rc::new(commands)));
    }

    pub(crate) fn all(cx: &App) -> Vec<ExCommand> {
        cx.try_global::<Self>()
            .map_or_else(Vec::new, |all| (all.0)(cx))
    }
}

/// The commands that Vim mode has by itself, with the short names that people type.
const OWN: [(&str, &str); 11] = [
    ("d", "delete"),
    ("g", "global"),
    ("j", "join"),
    ("noh", "nohlsearch"),
    ("norm", "normal"),
    ("red", "redo"),
    ("s", "substitute"),
    ("sor", "sort"),
    ("u", "undo"),
    ("v", "vglobal"),
    ("y", "yank"),
];

/// A line such as `2,5s/a/b/g`, in parts.
struct Line<'a> {
    rows: Option<Range<usize>>,
    name: &'a str,
    rest: &'a str,
}

pub(crate) fn is_own(name: &str, cx: &App) -> bool {
    let is_mapped = |shared: &Shared| shared.lines.contains_key(name);
    matches!(name, ">" | "<")
        || own(name).is_some()
        || map_command(name).is_some()
        || cx.try_global::<Shared>().is_some_and(is_mapped)
}

fn map_command(name: &str) -> Option<MapCommand> {
    let mut all = MapCommand::ALL.iter();
    let found = all.find(|(short, long, _)| is_short_for(name, short, long));
    found.map(|(.., command)| *command)
}

/// Whether a name is a command's whole name or its start, with at least the letters of `short`.
fn is_short_for(name: &str, short: &str, long: &str) -> bool {
    name.starts_with(short) && long.starts_with(name)
}

fn own(name: &str) -> Option<&'static str> {
    let own = OWN
        .iter()
        .find(|(short, long)| is_short_for(name, short, long));
    own.map(|(short, _)| *short)
}

/// The command's name in a line that somebody is typing.
pub(crate) fn name_in(line: &str) -> &str {
    let line = line.trim_start_matches(|c: char| !c.is_alphabetic());
    let end = line.find(|c: char| !c.is_alphanumeric() && c != '_');
    &line[..end.unwrap_or(line.len())]
}

impl Vim {
    pub(crate) fn run_line(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let caret_row = text.row(self.head(cx));
        let line = self.parse_line(line.trim_start(), caret_row, &text);
        if let Some(stands_for) = shared(cx).lines.get(line.name).cloned() {
            return self.run_named(line.name, &stands_for, window, cx);
        }
        if let Some(command) = map_command(line.name) {
            return self.change_mappings(command, line.rest, cx);
        }
        let rows = line.rows.clone().unwrap_or(caret_row..caret_row + 1);
        let accepts_typing = self.editor.read(cx).accepts_typing();
        let operator = match (line.name, own(line.name)) {
            (">", _) => Operator::Indent,
            ("<", _) => Operator::Outdent,
            (_, Some("d")) => Operator::Delete,
            (_, Some("y")) => Operator::Yank,
            ("", _) => {
                if line.rows.is_some() {
                    let caret = text.first_nonblank(rows.end - 1);
                    self.keep_jump(self.head(cx), cx);
                    self.select(Selection::caret(caret), cx);
                }
                return;
            }
            (_, Some("s")) if accepts_typing => return self.substitute(line.rest, rows, cx),
            (_, Some("u")) => return self.travel(1, true, cx),
            (_, Some("red")) => return self.travel(1, false, cx),
            (_, Some("noh")) => return self.mark_found(&snapshot, Vec::new(), cx),
            (_, Some("g")) => {
                let inverted = line.rest.strip_prefix('!');
                let rest = inverted.unwrap_or(line.rest);
                return self.run_in_found(rest, inverted.is_some(), line.rows, window, cx);
            }
            (_, Some("v")) => {
                return self.run_in_found(line.rest, true, line.rows, window, cx);
            }
            (_, Some("norm")) => return self.run_normal(line.rest, line.rows, window, cx),
            (_, Some("sor")) if accepts_typing => return self.sort(line.rest, line.rows, cx),
            (_, Some("j")) if accepts_typing => {
                self.select_rows(&rows, &text, cx);
                return self.join(1, true, cx);
            }
            (_, Some(_)) => return,
            (name, None) => return self.run_app_command(name, window, cx),
        };
        if operator != Operator::Yank && !accepts_typing {
            return;
        }
        self.select_rows(&rows, &text, cx);
        let command = Command {
            register: None,
            count: None,
            verb: Verb::Operate(operator, Target::Selection),
        };
        self.operate(operator, Target::Selection, &command, None, window, cx);
    }

    fn select_rows(&mut self, rows: &Range<usize>, text: &Text, cx: &mut Context<Self>) {
        self.ends = Ends {
            anchor: text.line(rows.start).start,
            head: text.line(rows.end - 1).start,
        };
        self.set_mode(Mode::VisualLine, cx);
    }

    /// Runs a name that `:map` made.
    fn run_named(
        &mut self,
        name: &str,
        stands_for: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running_names.iter().any(|running| running == name) {
            return self.show_message(tr!("`:{name}` runs itself"), cx);
        }
        self.running_names.push(name.to_owned());
        match stands_for.strip_prefix(':') {
            Some(line) => self.run_line(line, window, cx),
            None => self.feed(&parse_keys(stands_for), window, cx),
        }
        self.running_names.pop();
    }

    fn run_app_command(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut commands = ExCommands::all(cx).into_iter();
        match commands.find(|command| command.name == name) {
            Some(command) => {
                shared(cx).effects += 1;
                for action in command.actions {
                    window.dispatch_action(action, cx);
                }
            }
            None => self.show_message(tr!("Not a command: {name}"), cx),
        }
    }

    fn parse_line<'a>(&self, line: &'a str, caret_row: usize, text: &Text) -> Line<'a> {
        let row = |rest: &mut &'a str| self.address(rest, caret_row, text);
        let mut rest = line;
        let rows = if let Some(after) = rest.strip_prefix('%') {
            rest = after;
            Some(text.first_row()..text.last_row() + 1)
        } else {
            row(&mut rest).map(|first| {
                let last = rest.strip_prefix(',').and_then(|after| {
                    rest = after;
                    row(&mut rest)
                });
                let last = last.unwrap_or(first);
                first.min(last)..first.max(last) + 1
            })
        };
        let rest = rest.trim_start();
        let end = match rest.chars().next() {
            Some('>' | '<') => 1,
            _ => rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len()),
        };
        let (name, rest) = rest.split_at(end);
        Line { rows, name, rest }
    }

    /// Reads a line's number, `.`, `$` or a mark, and what is added to it.
    fn address(&self, rest: &mut &str, caret: usize, text: &Text) -> Option<usize> {
        let digits = |text: &str| {
            let end = text.find(|c: char| !c.is_ascii_digit());
            end.unwrap_or(text.len())
        };
        let first = rest.chars().next()?;
        let mut row = match first {
            '.' | '$' => {
                *rest = &rest[1..];
                if first == '.' { caret } else { text.last_row() }
            }
            '\'' => {
                let name = rest[1..].chars().next()?;
                let offset = self.marked(name)?;
                *rest = &rest[1 + name.len_utf8()..];
                text.row(offset)
            }
            '0'..='9' => {
                let (number, after) = rest.split_at(digits(rest));
                *rest = after;
                text.first_row() + number.parse::<usize>().ok()?.saturating_sub(1)
            }
            '+' | '-' => caret,
            _ => return None,
        };
        while let Some(sign @ ('+' | '-')) = rest.chars().next() {
            let (number, after) = rest[1..].split_at(digits(&rest[1..]));
            *rest = after;
            let number = number.parse().unwrap_or(1);
            row = if sign == '+' {
                row.saturating_add(number)
            } else {
                row.saturating_sub(number)
            };
        }
        Some(row.clamp(text.first_row(), text.last_row()))
    }

    /// Replaces in some rows what an expression finds: `/pattern/replacement/flags`.
    fn substitute(&mut self, line: &str, rows: Range<usize>, cx: &mut Context<Self>) {
        let mut parts = split_unescaped(line).into_iter();
        let (Some(pattern), replacement) = (parts.next(), parts.next().unwrap_or_default()) else {
            return;
        };
        let flags = parts.next().unwrap_or_default();
        let pattern = if pattern.is_empty() {
            let last = shared(cx).search.as_ref();
            last.map(|search| search.pattern.clone())
                .unwrap_or_default()
        } else {
            pattern
        };
        let mut search = Search::typed(&pattern, true);
        if flags.contains('i') || flags.contains('I') {
            search.options.matches_case = flags.contains('I');
        }
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let query = match FindQuery::new(&search.pattern, search.options) {
            Ok(Some(query)) => query,
            Ok(None) => return,
            Err(error) => return self.show_message(error.to_string(), cx),
        };
        shared(cx).search = Some(search);
        let range = text.rows_span(rows.start, rows.end - 1).range;
        let mut found = query.find(&snapshot, range.start);
        found.retain(|found| found.end <= range.end);
        if !flags.contains('g') {
            found.dedup_by_key(|found| text.row(found.start));
        }
        if found.is_empty() {
            return self.show_message(tr!("Not found: {pattern}"), cx);
        }
        let line_ending = self.buffer(cx).read(cx).line_ending();
        let changes = query.replace(&snapshot, &found, &with_groups(&replacement), line_ending);
        let edits = match &changes {
            Ok(changes) => changes.edits().iter(),
            Err(error) => return self.show_message(error.to_string(), cx),
        };
        let edits = edits.map(|Edit { range, text }| (range.clone(), text.clone()));
        self.edit(
            edits.collect(),
            |changes, text| {
                let last = changes.new_ranges().last();
                let row = last.map_or(0, |range| text.row(range.start));
                vec![text.first_nonblank(row)]
            },
            cx,
        );
    }
}

impl Search {
    /// A pattern that somebody typed. Its case counts when it has capital letters.
    pub fn typed(pattern: &str, is_forward: bool) -> Self {
        let pattern = pattern.replace(r"\<", r"\b").replace(r"\>", r"\b");
        let mut matches_case = false;
        let mut is_escaped = false;
        for character in pattern.chars() {
            matches_case |= character.is_uppercase() && !is_escaped;
            is_escaped = character == '\\' && !is_escaped;
        }
        Self {
            pattern,
            is_forward,
            options: FindOptions {
                matches_case,
                whole_words: false,
                is_regex: true,
            },
        }
    }
}

/// The parts between the character that a text starts with. A backslash keeps it in a part.
pub(crate) fn split_unescaped(text: &str) -> Vec<String> {
    let mut characters = text.chars();
    let Some(separator) = characters.next() else {
        return Vec::new();
    };
    let mut parts = vec![String::new()];
    while let Some(character) = characters.next() {
        let Some(part) = parts.last_mut() else {
            break;
        };
        if character == separator {
            parts.push(String::new());
        } else if character == '\\' {
            match characters.next() {
                Some(next) if next == separator => part.push(next),
                Some(next) => part.extend([character, next]),
                None => part.push(character),
            }
        } else {
            part.push(character);
        }
    }
    parts
}

/// Writes `&` and `\1` as the editor's search reads them.
fn with_groups(replacement: &str) -> String {
    let mut written = String::new();
    let mut characters = replacement.chars();
    while let Some(character) = characters.next() {
        match character {
            '&' => written.push_str("$&"),
            '$' => written.push_str("$$"),
            '\\' => match characters.next() {
                Some('0') => written.push_str("$&"),
                Some(digit @ '1'..='9') => written.push_str(&format!("${{{digit}}}")),
                Some('r' | 'n') => written.push_str("\\n"),
                Some('t') => written.push_str("\\t"),
                Some('\\') | None => written.push_str("\\\\"),
                Some(other) => written.push(other),
            },
            other => written.push(other),
        }
    }
    written
}
