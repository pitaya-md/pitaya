//! A vault of somebody who studies mathematics and history. It uses what the app can do, so that
//! there is something to show and to try.

use std::{fs, path::Path};

use anyhow::{Context as _, ensure};
use jiff::{ToSpan as _, civil::Date};

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("study/", $name)))),*]
    };
}

const FILES: &[(&str, &[u8])] = files![
    ".pitaya/bookmarks.json",
    ".pitaya/comments/Mathematics/Integrals.md.json",
    ".pitaya/inbox.md",
    ".pitaya/schema/properties.json",
    "Assignments/Assignments.md",
    "Assignments/Derivatives problem set.md",
    "Assignments/Essay on the fall of Rome.md",
    "Assignments/Map of the Silk Road.md",
    "Assignments/Presentation on the Renaissance.md",
    "Assignments/Proofs by induction.md",
    "Assignments/Quadratic equations quiz.md",
    "Assignments/Timeline of inventions.md",
    "Assignments/Unit circle flash cards.md",
    "Attachments/Formula sheet.pdf",
    "Attachments/al-khwarizmi.png",
    "Attachments/archimedes.png",
    "Attachments/euler.png",
    "Attachments/hypatia.png",
    "Attachments/lovelace.png",
    "Attachments/mandelbrot.png",
    "Attachments/newton.png",
    "Attachments/tangent.png",
    "Attachments/unit-circle.png",
    "Daily/{{today}}.md",
    "History/Ancient Egypt.md",
    "History/Ancient Greece.md",
    "History/French Revolution.md",
    "History/Industrial Revolution.md",
    "History/Mesopotamia.md",
    "History/Printing press.md",
    "History/Renaissance.md",
    "History/Roman Empire.md",
    "History/Silk Road.md",
    "History/Space Race.md",
    "History/Timeline.md",
    "Home.md",
    "Mathematics/Complex numbers.md",
    "Mathematics/Conic sections.md",
    "Mathematics/Derivatives.md",
    "Mathematics/Euler's identity.md",
    "Mathematics/Fibonacci and the golden ratio.md",
    "Mathematics/Integrals.md",
    "Mathematics/Limits.md",
    "Mathematics/Mandelbrot set.md",
    "Mathematics/Matrices.md",
    "Mathematics/Prime numbers.md",
    "Mathematics/Proof by induction.md",
    "Mathematics/Pythagorean theorem.md",
    "Mathematics/Quadratic equations.md",
    "Mathematics/Study map.canvas",
    "Mathematics/Taylor series.md",
    "Mathematics/Unit circle.md",
    "People/Ada Lovelace.md",
    "People/Al-Khwarizmi.md",
    "People/Archimedes.md",
    "People/Hypatia.md",
    "People/Isaac Newton.md",
    "People/Leonhard Euler.md",
    "People/People.md",
];

/// One line for each of the short notes in the folder of the vault itself: its title, what there is to
/// know, and a formula or a time. A line with `#` begins a subject, with its tag and its main note.
const TOPICS: &str = include_str!("study/topics.txt");

const DAY: &str = "{{today";

/// Writes the vault into a folder that is new or empty. Its dates are around `today`.
pub fn write(folder: &Path, today: Date) -> anyhow::Result<()> {
    fs::create_dir_all(folder).with_context(|| format!("cannot make {}", folder.display()))?;
    let is_empty = fs::read_dir(folder)?.next().is_none();
    ensure!(is_empty, "{} has files in it already", folder.display());
    for (name, content) in FILES {
        let path = folder.join(with_days(name, today)?);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match std::str::from_utf8(content) {
            Ok(text) => fs::write(path, with_days(text, today)?)?,
            Err(_) => fs::write(path, content)?,
        }
    }
    for (name, text) in short_notes() {
        fs::write(folder.join(format!("{name}.md")), text)?;
    }
    Ok(())
}

/// The title and the text of the notes of [`TOPICS`]. Each one links to others of its subject.
fn short_notes() -> Vec<(&'static str, String)> {
    let subjects = TOPICS.split("# ").filter_map(|subject| {
        let (head, lines) = subject.split_once('\n')?;
        let (tag, main) = head.split_once(" | ")?;
        let notes: Vec<_> = lines
            .lines()
            .filter_map(|it| it.split_once(" | "))
            .collect();
        Some((tag, main, notes))
    });
    let written =
        subjects.flat_map(|(tag, main, notes)| {
            let titles: Vec<_> = notes.iter().map(|(title, _)| *title).collect();
            let texts = notes.into_iter().enumerate().map(move |(index, (title, rest))| {
            let (fact, more) = rest.split_once(" | ").unwrap_or((rest, ""));
            let fact = fact.trim_end_matches(" |");
            let more = match (more, tag.starts_with("math")) {
                ("", _) => String::new(),
                (formula, true) => format!("\n$$\n{formula}\n$$\n"),
                (time, false) => format!("\n**When:** {time}\n"),
            };
            let near = titles[(index + 1) % titles.len()];
            let far = match index % 3 {
                0 => main,
                _ => titles[(index + 4) % titles.len()],
            };
            let text = format!(
                "---\ntags: [{tag}]\n---\n{fact}\n{more}\nSee also [[{near}]] and [[{far}]].\n"
            );
            (title, text)
        });
            texts.collect::<Vec<_>>()
        });
    written.collect()
}

/// How many notes are in the folder of the vault itself.
pub fn notes_at_the_top() -> usize {
    short_notes().len() + 1
}

pub fn notes() -> usize {
    let is_note = |name: &str| name.ends_with(".md") && !name.starts_with('.');
    FILES.iter().filter(|(name, _)| is_note(name)).count() + short_notes().len()
}

/// Puts days in the place of `{{today}}`, `{{today+3}}` and `{{today-3}}`.
fn with_days(text: &str, today: Date) -> anyhow::Result<String> {
    let mut parts = text.split(DAY);
    let mut written = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (days, rest) = part.split_once("}}").context("a day has no end")?;
        let days: i64 = if days.is_empty() { 0 } else { days.parse()? };
        written.push_str(&today.checked_add(days.days())?.to_string());
        written.push_str(rest);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vault_is_written_around_a_day_and_never_over_files() {
        let folder = tempfile::tempdir().unwrap();
        let vault = folder.path().join("Studies");
        write(&vault, jiff::civil::date(2026, 12, 30)).unwrap();
        assert!(vault.join("Daily/2026-12-30.md").is_file());
        let inbox = fs::read_to_string(vault.join(".pitaya/inbox.md")).unwrap();
        assert!(inbox.contains("📅 2026-12-30") && !inbox.contains(DAY));
        let short = fs::read_to_string(vault.join("Chain rule.md")).unwrap();
        assert!(short.contains("$$\n(f") && short.contains("[[Concavity]]"));
        assert_eq!(
            fs::read_dir(&vault).unwrap().count(),
            notes_at_the_top() + 7
        );
        assert!(write(&vault, jiff::civil::date(2026, 12, 30)).is_err());
    }
}
