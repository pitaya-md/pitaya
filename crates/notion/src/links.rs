//! Writes links from the new notes to what the import brings.

use notes_index::IncomingLinks;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use vault::VaultPath;

/// Notion gives a picture that fills the page at least this width.
const FULL_WIDTH: u32 = 700;
const PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'\\');

#[derive(Clone, Copy)]
pub(crate) struct Links<'a> {
    pub links: &'a IncomingLinks,
    /// The new folder in the vault.
    pub folder: &'a VaultPath,
}

impl Links<'_> {
    /// A link to the note or the file at `target`, which shows `label`.
    pub(crate) fn to(&self, target: &VaultPath, label: &str) -> String {
        let label = label.replace(['|', '[', ']', '\n'], " ");
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        match self.links.link_text(target) {
            Some(text) if label.is_empty() || label == text => format!("[[{text}]]"),
            Some(text) => format!("[[{text}|{label}]]"),
            // The new folder has a name that ends a link.
            None => {
                let label = if label.is_empty() {
                    target.name()
                } else {
                    &*label
                };
                format!("[{label}]({})", self.address_of(target))
            }
        }
    }

    fn address_of(&self, target: &VaultPath) -> String {
        let path = format!("/{}/{target}", self.folder);
        utf8_percent_encode(&path, PATH).to_string()
    }

    /// Shows the picture at `target`, in its own size when it is as wide as the page.
    pub(crate) fn picture(&self, target: &VaultPath, width: Option<u32>) -> String {
        let size = width.filter(|width| *width < FULL_WIDTH);
        let size = size.map(|width| format!("|{width}")).unwrap_or_default();
        match self.links.link_text(target) {
            Some(text) => format!("![[{text}{size}]]"),
            None => format!(
                "![{}]({})",
                size.trim_start_matches('|'),
                self.address_of(target)
            ),
        }
    }
}
