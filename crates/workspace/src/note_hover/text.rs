use gpui::{App, AppContext, Entity, Task};
use markdown::Frontmatter;
use note_text::{LinkedPlace, Subpath, find_place, find_section};
use vault::VaultPath;

use super::HoveredNote;
use crate::{
    links::{LinkEnd, find_link},
    open_vault::OpenVault,
};

/// How much of a note its preview has, in bytes. It is laid out before the next frame.
const LONGEST: usize = 32 * 1024;

/// The part of a note that a preview or a card shows.
pub struct NoteText {
    pub path: VaultPath,
    pub text: String,
}

impl NoteText {
    /// Reads the note in the background, with the text that is not saved yet when it is open.
    /// `None` when there is no such note.
    pub(super) fn load(
        note: HoveredNote,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> Task<Option<Self>> {
        let (file, subpath, place) = match note {
            HoveredNote::File { path, place } => (Task::ready(Some(path)), None, place),
            HoveredNote::Link { from, target } => {
                let Some(LinkedPlace { file, subpath }) = LinkedPlace::read(&target) else {
                    return Task::ready(None);
                };
                let file = match file {
                    None => Task::ready(Some(from)),
                    Some(file) => {
                        let found = find_link(file, from, vault, cx);
                        cx.background_spawn(async move {
                            match found.await {
                                LinkEnd::File(path) => Some(path),
                                LinkEnd::Missing(_) => None,
                            }
                        })
                    }
                };
                (file, subpath, 0)
            }
        };
        Self::read(file, vault, cx, move |text| {
            let found = subpath.and_then(|subpath| find_place(text, &subpath));
            let place = found.map_or(place, |found| found.start);
            Some(part(text, place))
        })
    }

    /// Reads a note in the background, or only what `subpath` names in it. `None` when one of them
    /// is not there.
    pub fn load_section(
        path: VaultPath,
        subpath: Option<Subpath>,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> Task<Option<Self>> {
        Self::read(
            Task::ready(Some(path)),
            vault,
            cx,
            move |text| match subpath {
                None => Some(part(text, 0)),
                Some(subpath) => {
                    let section = find_section(text, &subpath)?;
                    Some(part(&text[..section.end], section.start))
                }
            },
        )
    }

    fn read(
        file: Task<Option<VaultPath>>,
        vault: &Entity<OpenVault>,
        cx: &mut App,
        choose: impl FnOnce(&str) -> Option<&str> + Send + 'static,
    ) -> Task<Option<Self>> {
        let vault = vault.downgrade();
        cx.spawn(async move |cx| {
            let path = file.await.filter(VaultPath::is_markdown)?;
            let (vault, open) = vault
                .read_with(cx, |vault, cx| {
                    let open = vault.document(&path);
                    let open = open.map(|open| open.read(cx).buffer().read(cx).snapshot());
                    (vault.vault().clone(), open)
                })
                .ok()?;
            cx.background_spawn(async move {
                let text = match open {
                    Some(open) => open.to_string().into(),
                    None => {
                        let note = vault.read(&path);
                        let note =
                            note.inspect_err(|error| log::debug!("a note has no preview: {error}"));
                        note.ok()?.text
                    }
                };
                let text = choose(&text)?.to_owned();
                Some(Self { path, text })
            })
            .await
        })
    }

    pub fn is_empty(&self) -> bool {
        let body = Frontmatter::read(&self.text).map_or(0, |found| found.range().end);
        self.text[body..].trim().is_empty()
    }
}

/// The text from the line of `place` on, or all of it for a place in the properties. A long one
/// ends with a whole line.
fn part(text: &str, place: usize) -> &str {
    let body = Frontmatter::read(text).map_or(0, |found| found.range().end);
    let place = text.floor_char_boundary(place);
    let start = match text[..place].rfind('\n') {
        Some(line) if line >= body => line + 1,
        _ => 0,
    };
    let rest = &text[start..];
    if rest.len() <= LONGEST {
        return rest.trim_end();
    }
    let most = &rest[..rest.floor_char_boundary(LONGEST)];
    most.rfind('\n').map_or(most, |line| &most[..line])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_starts_at_its_place_and_stays_short() {
        let note = "---\ntags: a\n---\nFirst\n\n## Second\n\nText é\n";
        let second = note.find("ond").unwrap();
        assert_eq!(part(note, 0), note.trim_end());
        assert_eq!(part(note, 6), note.trim_end());
        assert_eq!(part(note, second), "## Second\n\nText é");
        assert_eq!(part(note, usize::MAX), "");

        let long = "é é é é\n".repeat(LONGEST);
        let short = part(&long, 0);
        assert!(short.len() <= LONGEST && short.ends_with('é'));
    }
}
