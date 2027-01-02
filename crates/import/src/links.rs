use notes_index::IncomingLinks;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use vault::VaultPath;

/// A picture at least this wide fills the page.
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

/// Writes links to what comes, also when its name or its folder would end a link.
#[derive(Clone, Copy)]
pub struct Links<'a> {
    pub links: &'a IncomingLinks,
}

impl Links<'_> {
    /// A link to the note or the file at `target`, which shows `label`.
    pub fn to(&self, target: &VaultPath, label: &str) -> String {
        let label = label.replace(['|', '[', ']', '\n'], " ");
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        match self.links.link_text(target) {
            Some(text) if label.is_empty() || label == text => format!("[[{text}]]"),
            Some(text) => format!("[[{text}|{label}]]"),
            // The folder of the import has a name that ends a link.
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
        let path = format!("/{}", self.links.place(target).unwrap_or(target));
        utf8_percent_encode(&path, PATH).to_string()
    }

    /// Shows the picture at `target`, in its own size when it is as wide as the page.
    pub fn picture(&self, target: &VaultPath, width: Option<u32>) -> String {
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
