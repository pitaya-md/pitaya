//! Files that come into a note from outside: pasted pictures, and files that are pasted or dropped.

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{ClipboardEntry, ClipboardItem, Image};
use language::tr;
use markdown_ui::is_image;
use settings::{EditorSettings, ImageStorage};
use vault::{FileName, PathError, Vault, VaultPath};

use crate::links::is_document_kind;

/// Something that a note gets a link to.
pub(crate) enum Attachment {
    Picture(Image),
    File(PathBuf),
}

impl Attachment {
    /// What a paste attaches: copied files, which the system gives with their names as text, or a
    /// picture without text.
    pub fn from_clipboard(item: &ClipboardItem) -> Vec<Self> {
        let files: Vec<_> = copied_files(item).into_iter().map(Self::File).collect();
        if !files.is_empty() {
            return files;
        }
        let entries = item.entries();
        let has_text = entries.iter().any(
            |entry| matches!(entry, ClipboardEntry::String(text) if !text.text().trim().is_empty()),
        );
        if has_text {
            return Vec::new();
        }
        let picture = entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(Self::Picture(image.clone())),
            _ => None,
        });
        picture.into_iter().collect()
    }

    /// The path that it already has in the vault.
    pub fn path_in(&self, vault: &Vault) -> Option<VaultPath> {
        let Self::File(file) = self else {
            return None;
        };
        let file = dunce::canonicalize(file).ok()?;
        let relative = file.strip_prefix(vault.location()).ok()?;
        let path = VaultPath::parse(relative.to_str()?).ok()?;
        vault.snapshot().contains(&path).then_some(path)
    }

    /// Its name and its bytes. Blocks.
    pub fn read(self) -> io::Result<(FileName, Vec<u8>)> {
        let (name, bytes) = match self {
            Self::Picture(image) => {
                let time = SystemTime::now().duration_since(UNIX_EPOCH);
                let time = time.map_err(io::Error::other)?.as_millis();
                let name = format!("paste-{time}.{}", image.format.extension());
                (name, image.bytes)
            }
            Self::File(file) if file.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    tr!("a note can hold files, and this is a folder").as_str(),
                ));
            }
            Self::File(file) => (portable_name(&file), fs::read(&file)?),
        };
        let name = FileName::parse(&name).map_err(io::Error::other)?;
        Ok((name, bytes))
    }
}

/// The files that were copied outside of the app.
pub fn copied_files(item: &ClipboardItem) -> Vec<PathBuf> {
    let entries = item.entries();
    let files = entries.iter().filter_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
        _ => None,
    });
    let files: Vec<_> = files.flatten().cloned().collect();
    if files.is_empty() && cfg!(target_os = "linux") {
        return named_files(item).unwrap_or_default();
    }
    files
}

/// GPUI only gives the text of copied files on Linux: the path of each on a line of its own. The
/// same text can come from an editor or a terminal, and a private file must not get into the vault
/// that way. So each path has to lead to a file of a kind that people attach.
fn named_files(item: &ClipboardItem) -> Option<Vec<PathBuf>> {
    let [ClipboardEntry::String(text)] = item.entries() else {
        return None;
    };
    // Only what this app copied has it.
    if text.metadata.is_some() {
        return None;
    }
    let files = text.text().lines().map(PathBuf::from);
    files
        .map(|file| (is_attachable(&file) && file.is_file()).then_some(file))
        .collect()
}

fn is_attachable(file: &Path) -> bool {
    let extension = file.extension().and_then(OsStr::to_str);
    let is_known =
        extension.is_some_and(|kind| is_document_kind(kind) || kind.eq_ignore_ascii_case("zip"));
    let mut parts = file.components();
    let is_hidden = parts.any(|part| part.as_os_str().as_encoded_bytes().starts_with(b"."));
    file.is_absolute() && is_known && !is_hidden
}

/// The name of a file without what other systems cannot store.
fn portable_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "-");
    name.trim_end_matches(['.', ' ']).to_owned()
}

/// Where the settings want the attachments of a note.
pub fn folder(settings: &EditorSettings, note: &VaultPath) -> Result<VaultPath, PathError> {
    match settings.image_storage {
        ImageStorage::NextToNote => Ok(note.parent().unwrap_or_else(VaultPath::root)),
        ImageStorage::VaultRoot => Ok(VaultPath::root()),
        ImageStorage::Folder => VaultPath::root().resolve(&settings.image_folder),
    }
}

/// How a note writes its links to files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkStyle {
    /// `![[picture.png]]`
    Wiki,
    /// `![picture.png](./picture.png)`
    Markdown,
}

impl LinkStyle {
    /// The style of the last picture, or else of any link between notes. A note with neither gets
    /// Markdown.
    pub fn of(text: &str) -> Self {
        let is_wiki = match text.rfind("![") {
            Some(picture) => text[picture..].starts_with("![["),
            None => text.contains("[["),
        };
        if is_wiki { Self::Wiki } else { Self::Markdown }
    }
}

/// The link to a file in a note at `note`. A picture shows in the note.
pub(crate) fn link(
    file: &VaultPath,
    note: &VaultPath,
    files: &vault::Snapshot,
    style: LinkStyle,
) -> String {
    let embed = if is_image(file.name()) { "!" } else { "" };
    if style == LinkStyle::Wiki && !file.as_str().contains(['#', '^', '|', '[', ']']) {
        let mut others = files.entries().filter(|entry| entry.path() != file);
        let is_unique = others.all(|entry| !entry.name().eq_ignore_ascii_case(file.name()));
        let target = if is_unique {
            file.name()
        } else {
            file.as_str()
        };
        return format!("{embed}[[{target}]]");
    }
    let mut label = String::new();
    for character in file.name().chars() {
        if matches!(character, '[' | ']' | '\\') {
            label.push('\\');
        }
        label.push(character);
    }
    format!("{embed}[{label}]({})", destination(file, note))
}

/// The way from the folder of a note to a file, as the destination of a link.
pub fn destination(file: &VaultPath, note: &VaultPath) -> String {
    let folder = note.parent().unwrap_or_else(VaultPath::root);
    let shared = file.components().zip(folder.components());
    let shared = shared.take_while(|(left, right)| left == right).count();
    let climbs = folder.components().count() - shared;
    let mut destination = if climbs == 0 {
        "./".to_owned()
    } else {
        "../".repeat(climbs)
    };
    let below = file.components().skip(shared).collect::<Vec<_>>().join("/");
    let mut buffer = [0; 4];
    for character in below.chars() {
        let ends_link = character.is_whitespace() || character.is_control();
        if ends_link || "%#?<>&()\\".contains(character) {
            for byte in character.encode_utf8(&mut buffer).bytes() {
                destination.push_str(percent_encoding::percent_encode_byte(byte));
            }
        } else {
            destination.push(character);
        }
    }
    destination
}
