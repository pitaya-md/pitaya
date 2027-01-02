//! Writes the blocks of a page.

use html_markdown::blocks::prefixed;
use markdown::{ClockTime, Date, Repeat, RepeatUnit};

use crate::{
    Finding,
    inline::Writer,
    page::{Block, LOG},
};

const OPEN: [&str; 7] = [
    "TODO",
    "DOING",
    "NOW",
    "LATER",
    "WAITING",
    "WAIT",
    "IN-PROGRESS",
];
const CANCELED: [&str; 2] = ["CANCELED", "CANCELLED"];
/// What Logseq keeps about a block for its own screens.
const OF_THE_APP: [&str; 7] = [
    "collapsed",
    "id",
    "background-color",
    "heading",
    "created-at",
    "updated-at",
    "ls-type",
];

/// A date of a task, with what comes after it.
struct Planned {
    day: Date,
    hour: Option<ClockTime>,
    repeat: Option<Repeat>,
}

/// Whether only Logseq has a use for a property.
pub(crate) fn is_of_the_app(name: &str) -> bool {
    OF_THE_APP.contains(&name) || name.starts_with("hl-") || name.starts_with("logseq.")
}

/// Whether the first word of a block says how far a task is.
pub(crate) fn is_state(word: &str) -> bool {
    word == "DONE" || OPEN.contains(&word) || CANCELED.contains(&word)
}

impl Writer<'_> {
    /// The lines of a block without its bullet, and what the bullet is.
    pub(crate) fn block_text(&mut self, block: &Block<'_>) -> String {
        let mut lines: Vec<&str> = block.lines.clone();
        let (mut scheduled, mut deadline) = (None, None);
        lines.retain(|line| {
            let line = line.trim();
            let plan = [("SCHEDULED:", &mut scheduled), ("DEADLINE:", &mut deadline)];
            for (name, place) in plan {
                if let Some(planned) = line.strip_prefix(name).and_then(planned) {
                    *place = Some(planned);
                    return false;
                }
            }
            true
        });
        let first = lines.first().copied().unwrap_or_default();
        let (state, rest) = first.split_once(' ').unwrap_or((first, ""));
        let mark = if OPEN.contains(&state) {
            if state != "TODO" {
                self.findings.insert(Finding::TaskState);
            }
            "[ ] "
        } else if state == "DONE" || CANCELED.contains(&state) {
            "[x] "
        } else {
            ""
        };
        let (mut text, others) =
            self.first_lines(&lines, if mark.is_empty() { first } else { rest });
        if CANCELED.contains(&state) {
            self.findings.insert(Finding::TaskState);
            text = format!("~~{text}~~");
        }
        text.insert_str(0, mark);
        if let (Some(scheduled), Some(_)) = (&scheduled, &deadline) {
            self.findings.insert(Finding::Scheduled);
            text.push_str(&format!(" (scheduled {})", scheduled.day));
        }
        if let Some(planned) = deadline.or(scheduled) {
            text.push_str(&format!(" 📅 {}", planned.day));
            if let Some(hour) = planned.hour {
                text.push_str(&format!(" {hour}"));
            }
            if let Some(repeat) = planned.repeat {
                text.push_str(&format!(" 🔁 {repeat}"));
            }
        }
        let id = block.properties.iter().find(|(name, _)| *name == "id");
        let id = id.filter(|(_, id)| self.source.is_named(id));
        let mut alone = None;
        if let Some((_, id)) = id {
            // An id ends the paragraph that it names, and what is not one gets it below.
            match others.first().is_none_or(|next| next.is_empty()) && !text.starts_with("```") {
                true => text.push_str(&format!(" ^{id}")),
                false => alone = Some(format!("\n^{id}")),
            }
        }
        let others = others.into_iter().chain(alone);
        for line in others {
            text.push('\n');
            text.push_str(&line);
        }
        for (name, value) in &block.properties {
            if *name == LOG {
                self.findings.insert(Finding::TimeLog);
            } else if !is_of_the_app(name) {
                self.findings.insert(Finding::BlockProperty);
                text.push_str(&format!("\n{name}:: {}", self.line(value)));
            }
        }
        text
    }

    /// The first line and those after it, with the blocks of Org mode that Logseq also has in Markdown.
    fn first_lines(&mut self, lines: &[&str], first: &str) -> (String, Vec<String>) {
        let mut written: Vec<String> = Vec::new();
        let mut fence: Option<String> = None;
        let mut lines = std::iter::once(first).chain(lines.iter().skip(1).copied());
        while let Some(line) = lines.next() {
            let trimmed = line.trim();
            if let Some(mark) = &fence {
                if trimmed.starts_with(&**mark) {
                    fence = None;
                }
                written.push(line.to_owned());
                continue;
            }
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fence = Some(trimmed[..3].to_owned());
                written.push(line.to_owned());
                continue;
            }
            let begin = trimmed.get(.."#+BEGIN_".len());
            let begin = begin.filter(|begin| begin.eq_ignore_ascii_case("#+BEGIN_"));
            let Some(begin) = begin else {
                written.push(self.line(line));
                continue;
            };
            let (kind, more) = trimmed[begin.len()..]
                .split_once(' ')
                .unwrap_or((&trimmed[begin.len()..], ""));
            let kind = kind.to_lowercase();
            let end = format!("#+end_{kind}");
            let inner: Vec<_> = lines
                .by_ref()
                .take_while(|line| line.trim().to_lowercase() != end)
                .collect();
            written.extend(
                self.org_block(&kind, more.trim(), &inner)
                    .split('\n')
                    .map(str::to_owned),
            );
        }
        let mut written = written.into_iter();
        (written.next().unwrap_or_default(), written.collect())
    }

    fn org_block(&mut self, kind: &str, more: &str, lines: &[&str]) -> String {
        let code = |language: &str| format!("```{language}\n{}\n```", lines.join("\n"));
        match kind {
            "src" => return code(more.split(' ').next().unwrap_or_default()),
            "example" | "export" => return code(""),
            "query" => {
                self.findings.insert(Finding::Macro);
                return code("");
            }
            _ => {}
        }
        let text: Vec<_> = lines.iter().map(|line| self.line(line)).collect();
        let text = text.join("\n");
        match kind {
            "quote" => prefixed(&text, "> "),
            "note" | "tip" | "important" | "caution" | "warning" => {
                format!("> [!{kind}]\n{}", prefixed(&text, "> "))
            }
            "pinned" => format!("> [!important]\n{}", prefixed(&text, "> ")),
            _ => text,
        }
    }
}

/// Reads a date such as `<2024-01-31 Wed 10:00 .+1w>`.
fn planned(text: &str) -> Option<Planned> {
    let text = text.trim().strip_prefix('<')?.strip_suffix('>')?;
    let mut words = text.split_whitespace();
    let day = Date::parse(words.next()?)?;
    let (mut hour, mut repeat) = (None, None);
    for word in words {
        if let Some((hours, minutes)) = word.split_once(':') {
            hour = ClockTime::new(hours.parse().ok()?, minutes.get(..2)?.parse().ok()?);
        } else if word.contains('+') {
            repeat = repeated(word);
        }
    }
    Some(Planned { day, hour, repeat })
}

fn repeated(text: &str) -> Option<Repeat> {
    let (kind, step) = text.split_at(text.find(|c: char| c.is_ascii_digit())?);
    let unit = match step.chars().next_back()? {
        'd' => RepeatUnit::Day,
        'w' => RepeatUnit::Week,
        'm' => RepeatUnit::Month,
        'y' => RepeatUnit::Year,
        _ => return None,
    };
    Some(Repeat {
        unit,
        interval: step[..step.len() - 1].parse().ok()?,
        day_of_month: None,
        when_done: kind == ".+",
    })
}
