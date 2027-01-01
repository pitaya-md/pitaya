use markdown::Document;
use note_text::{FileLink, LinkTarget, LinkedPlace, Subpath, address_scheme, find_place};
use notes_index::{LinkSyntax, find_picture, new_note_path};

use crate::{CoreError, OpenVault, open_vault::parse};

/// Where a link leads that leaves its note.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoteLink {
    Web {
        address: String,
    },
    /// Another app opens it, so the person has to agree first.
    App {
        address: String,
    },
    /// It could run something, so nothing opens it.
    Refused,
    Tag {
        tag: String,
    },
    /// For [`OpenVault::follow_link`].
    File {
        target: String,
        /// Whether it is written as `[[target]]`.
        is_wiki: bool,
    },
}

/// What a link to a file of the vault leads to.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LinkEnd {
    /// The file, or the one that a new note would be. `None` when there is no such file and it would
    /// not be a note.
    pub path: Option<String>,
    pub is_missing: bool,
    /// The line of the heading or block that the link names, in the text after the frontmatter.
    pub line: Option<u32>,
}

impl NoteLink {
    /// `None` for a link into its own note.
    pub(crate) fn new(target: &LinkTarget) -> Option<Self> {
        Some(match target {
            LinkTarget::Tag(tag) => Self::Tag { tag: tag.clone() },
            LinkTarget::Footnote { .. } => return None,
            LinkTarget::Note { name, subpath } => {
                let place = match subpath {
                    Some(Subpath::Heading(heading)) => format!("#{heading}"),
                    Some(Subpath::Block(block)) => format!("#^{block}"),
                    None => String::new(),
                };
                Self::File {
                    target: format!("{name}{place}"),
                    is_wiki: true,
                }
            }
            LinkTarget::Destination(address) if address.starts_with("//") => Self::Web {
                address: format!("https:{address}"),
            },
            LinkTarget::Destination(address) => {
                let scheme = address_scheme(address).map(str::to_ascii_lowercase);
                let address = address.clone();
                match scheme.as_deref() {
                    None => Self::File {
                        target: address,
                        is_wiki: false,
                    },
                    Some("http" | "https" | "mailto") => Self::Web { address },
                    Some("file" | "javascript" | "data" | "vbscript" | "content" | "intent") => {
                        Self::Refused
                    }
                    Some(_) => Self::App { address },
                }
            }
        })
    }
}

fn read(target: &str, is_wiki: bool) -> Option<LinkedPlace> {
    if !is_wiki {
        return LinkedPlace::read(&LinkTarget::Destination(target.to_owned()));
    }
    let (name, place) = match target.split_once('#') {
        Some((name, place)) => (name, Some(place)),
        None => (target, None),
    };
    LinkedPlace::read(&LinkTarget::Note {
        name: name.to_owned(),
        subpath: place.map(|place| match place.strip_prefix('^') {
            Some(block) => Subpath::Block(block.to_owned()),
            None => Subpath::Heading(place.to_owned()),
        }),
    })
}

fn line_of(text: &str, subpath: &Subpath) -> Option<u32> {
    let place = find_place(text, subpath)?;
    let document = Document::parse(text).ok()?;
    let body = document.frontmatter().map_or(0, |part| part.range().end);
    Some(text.get(body..place.start)?.matches('\n').count() as u32)
}

#[uniffi::export]
impl OpenVault {
    /// The file of a picture that the note `from` shows, as a path of the system.
    pub fn find_picture(&self, from: &str, destination: &str) -> Result<Option<String>, CoreError> {
        let found = find_picture(self.vault(), &parse(from)?, destination);
        let found = found.map(|path| self.vault().location().join(path.as_str()));
        Ok(found.map(|path| path.to_string_lossy().into_owned()))
    }

    /// The file that a link in the note `from` leads to.
    pub fn follow_link(
        &self,
        from: &str,
        target: &str,
        is_wiki: bool,
    ) -> Result<LinkEnd, CoreError> {
        let from = parse(from)?;
        let place = read(target, is_wiki);
        let (file, subpath) = place.map_or((None, None), |place| (place.file, place.subpath));
        let notes = self.notes()?;
        let found = match &file {
            None => Some(&from),
            Some(FileLink::Name(name)) => notes.follow_wiki_link(name, &from),
            Some(FileLink::Path(path)) => notes.follow_path(path, &from),
        };
        if let Some(path) = found {
            let line = match subpath.filter(|_| path.is_markdown()) {
                Some(subpath) => line_of(&self.read_text(path.as_str())?.text, &subpath),
                None => None,
            };
            return Ok(LinkEnd {
                path: Some(path.as_str().to_owned()),
                is_missing: false,
                line,
            });
        }
        let new = match &file {
            None => None,
            Some(FileLink::Name(name)) => new_note_path(LinkSyntax::Wiki, name, &from),
            Some(FileLink::Path(path)) => new_note_path(LinkSyntax::Markdown, path, &from),
        };
        Ok(LinkEnd {
            path: new.map(|path| path.as_str().to_owned()),
            is_missing: true,
            line: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_link_finds_its_file_and_its_place_or_the_note_to_make() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("Plans")).unwrap();
        let trip = "---\nstatus: open\n---\n\n# One\n\n## Next steps!\ntext ^here\n";
        fs::write(folder.path().join("Plans/Trip.md"), trip).unwrap();
        fs::write(folder.path().join("Plans/Map one.pdf"), "").unwrap();
        fs::write(folder.path().join("Week.md"), "").unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let follow = |target: &str, is_wiki| {
            let end = vault.follow_link("Plans/Trip.md", target, is_wiki);
            let end = end.unwrap();
            (end.path, end.is_missing, end.line)
        };
        let some = |path: &str| Some(path.to_owned());
        let trip = some("Plans/Trip.md");
        assert_eq!(
            follow("trip#next steps!", true),
            (trip.clone(), false, Some(3))
        );
        assert_eq!(follow("Trip#^here", true).2, Some(4));
        assert_eq!(follow("Trip.md#next-steps", false), (trip, false, Some(3)));
        assert_eq!(
            follow("Map%20one.pdf", false),
            (some("Plans/Map one.pdf"), false, None)
        );
        assert_eq!(follow("New", true), (some("New.md"), true, None));
        assert_eq!(follow("New", false), (some("Plans/New.md"), true, None));
        assert_eq!(follow("missing.pdf", true), (None, true, None));
    }
}
