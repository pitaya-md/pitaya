use std::cmp::Reverse;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use markdown::Document;
use vault::{Entry, Vault, VaultPath};

use crate::CoreError;

/// How much of a note is read for its first line. The larger part is for a frontmatter that does not
/// end in the smaller one.
const HEADS: [u64; 2] = [4 * 1024, 64 * 1024];
const LONGEST_LINE: usize = 200;

/// What a list shows of a note.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteSummary {
    pub path: String,
    pub title: String,
    /// Empty at the top of the vault.
    pub folder: String,
    /// In milliseconds since 1970, as JavaScript counts.
    pub modified: f64,
    /// The first line with text, without marks of Markdown. Empty when the note has none.
    pub first_line: String,
}

/// The notes of the vault in the folder `vault` that changed last, the newest first. It looks at the
/// disk on every call and changes nothing there.
#[uniffi::export]
pub fn recent_notes(vault: &str, limit: u32) -> Result<Vec<NoteSummary>, CoreError> {
    let vault = Vault::open_once(vault)?;
    let snapshot = vault.snapshot();
    let mut notes: Vec<_> = snapshot
        .entries()
        .filter(|entry| entry.path().is_markdown())
        .filter_map(|entry| Some((entry.stamp()?.modified, entry)))
        .collect();
    notes.sort_unstable_by_key(|(modified, entry)| (Reverse(*modified), entry.path().as_str()));
    notes.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    let summaries = notes.into_iter();
    Ok(summaries
        .map(|(modified, entry)| summary(&vault, entry, modified))
        .collect())
}

fn summary(vault: &Vault, entry: &Entry, modified: SystemTime) -> NoteSummary {
    let path = entry.path();
    let since_1970 = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    // A note that cannot be read is still in the list, where opening it tells why.
    let first_line = vault
        .locate(path)
        .ok()
        .and_then(|location| read_first_line(&location).ok())
        .unwrap_or_default();
    NoteSummary {
        path: path.as_str().into(),
        title: path.split_extension().0.into(),
        folder: path
            .parent()
            .as_ref()
            .map_or("", VaultPath::as_str)
            .to_owned(),
        modified: since_1970.as_secs_f64() * 1000.,
        first_line,
    }
}

fn read_first_line(location: &Path) -> io::Result<String> {
    let mut file = File::open(location)?;
    let mut bytes = Vec::new();
    for size in HEADS {
        let missing = size - bytes.len() as u64;
        file.by_ref().take(missing).read_to_end(&mut bytes)?;
        let text = valid_text(&bytes);
        let is_whole = (bytes.len() as u64) < size;
        if let Some(line) = first_line(text, is_whole) {
            return Ok(line);
        }
    }
    Ok(String::new())
}

/// The bytes up to where they stop being text, which can be in the middle of a character.
fn valid_text(bytes: &[u8]) -> &str {
    let text = bytes.utf8_chunks().next().map_or("", |chunk| chunk.valid());
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// `None` when `head` ends inside of the frontmatter.
fn first_line(head: &str, is_whole: bool) -> Option<String> {
    let document = Document::parse(head).ok()?;
    let body = match document.frontmatter() {
        Some(frontmatter) => frontmatter.range().end,
        None if !is_whole && head.starts_with("---") => return None,
        None => 0,
    };
    let text = search::plain_text(&head[body..]);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    Some(
        line.unwrap_or_default()
            .chars()
            .take(LONGEST_LINE)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn lists_the_newest_notes_with_their_first_line() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let long = format!("---\nabout: {}\n---\nAfter it", "word ".repeat(2000));
        let notes = [
            ("Old.md", "never listed"),
            ("Empty.md", ""),
            (
                "Plans/Trip.md",
                "---\ntags: [a]\n---\n\n# **Trip** to [[Rome]]\nMore",
            ),
            ("Long.md", &long),
            ("Picture.png", "not a note"),
            (".hidden/Secret.md", "not shown"),
        ];
        std::fs::create_dir_all(root.join(".pitaya")).unwrap();
        for (age, (path, text)) in notes.iter().enumerate() {
            let location = root.join(path);
            std::fs::create_dir_all(location.parent().unwrap()).unwrap();
            std::fs::write(&location, text).unwrap();
            let modified = UNIX_EPOCH + Duration::from_secs(age as u64);
            let file = File::options().write(true).open(location).unwrap();
            file.set_modified(modified).unwrap();
        }
        let summary = |path: &str, title: &str, folder: &str, modified, first_line: &str| {
            let [path, title, folder, first_line] =
                [path, title, folder, first_line].map(str::to_owned);
            NoteSummary {
                path,
                title,
                folder,
                modified,
                first_line,
            }
        };
        assert_eq!(
            recent_notes(root.to_str().unwrap(), 3).unwrap(),
            [
                summary("Long.md", "Long", "", 3000., "After it"),
                summary("Plans/Trip.md", "Trip", "Plans", 2000., "Trip to Rome"),
                summary("Empty.md", "Empty", "", 1000., ""),
            ]
        );
        assert_eq!(std::fs::read_dir(root.join(".pitaya")).unwrap().count(), 0);
    }
}
