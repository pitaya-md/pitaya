use std::{
    borrow::{Borrow, Cow},
    cmp::Ordering,
    sync::Arc,
};

use percent_encoding::percent_decode_str;
use unicode_normalization::UnicodeNormalization;
use vault::VaultPath;

use crate::LinkSyntax;

/// What a link says about the file it leads to, in the form in which file paths are compared.
///
/// Every file that a target can lead to has the same name, so a change to a file only concerns the
/// targets with its name. Targets sort by that name first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Target {
    /// The path that the link names, or its end.
    pub path: Arc<str>,
    /// For a Markdown link, the path seen from the folder of the note.
    pub near: Option<Arc<str>>,
}

impl Target {
    /// The text is as [`Link::target`](crate::Link::target) has it.
    pub fn of(syntax: LinkSyntax, text: &str, source: &VaultPath) -> Option<Self> {
        match syntax {
            LinkSyntax::Wiki | LinkSyntax::Card => Self::wiki(text),
            LinkSyntax::Markdown | LinkSyntax::Definition => Self::markdown(text, source),
        }
    }

    /// `[[text]]`. The folder of the note has no say in it.
    pub fn wiki(text: &str) -> Option<Self> {
        let text = text.trim().replace('\\', "/");
        let path = text
            .strip_prefix("./")
            .or_else(|| text.strip_prefix('/'))
            .unwrap_or(&text);
        let path = key(path);
        (name(&path) != ".md").then_some(Self { path, near: None })
    }

    /// `[text](path)` in the note at `source`. The path has no escapes left.
    /// A leading `/` stands for the vault.
    pub fn markdown(path: &str, source: &VaultPath) -> Option<Self> {
        let target = Self::wiki(path)?;
        let folder = source.parent().filter(|_| !path.starts_with('/'));
        let near = folder
            .and_then(|folder| folder.resolve(path).ok())
            .map(|path| key(path.as_str()))
            .filter(|near| name(near) == target.name());
        Some(Self { near, ..target })
    }

    /// The target that sorts before every other one with this name.
    pub fn first_with(name: &str) -> Self {
        Self {
            path: name.into(),
            near: None,
        }
    }

    pub fn name(&self) -> &str {
        name(&self.path)
    }
}

impl Ord for Target {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name()
            .cmp(other.name())
            .then_with(|| self.path.len().cmp(&other.path.len()))
            .then_with(|| self.path.cmp(&other.path))
            .then_with(|| self.near.cmp(&other.near))
    }
}

impl PartialOrd for Target {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The name at the end of the [`key`] of a file. It shares the text of the key.
#[derive(Clone, Debug)]
pub(crate) struct FileName {
    key: Arc<str>,
    start: u32,
}

impl FileName {
    pub fn of(key: &Arc<str>) -> Self {
        Self {
            start: (key.len() - name(key).len()) as u32,
            key: key.clone(),
        }
    }

    fn as_str(&self) -> &str {
        &self.key[self.start as usize..]
    }
}

impl Borrow<str> for FileName {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl Ord for FileName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for FileName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for FileName {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for FileName {}

/// The form in which paths are compared: composed, in lower case, and with the extension of a note
/// even for other files, because `[[image.png]]` can mean a note too.
pub(crate) fn key(path: &str) -> Arc<str> {
    let mut key = if path.is_ascii() {
        path.to_ascii_lowercase()
    } else {
        path.nfc().collect::<String>().to_lowercase()
    };
    if !key.ends_with(".md") {
        key.push_str(".md");
    }
    key.into()
}

/// Property names mean the same in any case.
pub(crate) fn property_key(key: &str) -> Arc<str> {
    key.to_lowercase().into()
}

pub(crate) fn name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The path and the fragment of a link destination, or nothing for a web address. The path is empty
/// when the link stays in its own note.
pub(crate) fn split_destination(destination: &str) -> Option<(Cow<'_, str>, Option<&str>)> {
    if has_scheme(destination) || destination.starts_with("//") {
        return None;
    }
    let (path, fragment) = match destination.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (destination, None),
    };
    let decoded = percent_decode_str(path)
        .decode_utf8()
        .unwrap_or(Cow::Borrowed(path));
    (fragment.is_some() || !decoded.trim().is_empty()).then_some((decoded, fragment))
}

/// One letter before the colon is the drive of a Windows path.
fn has_scheme(destination: &str) -> bool {
    destination.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    })
}
