use language::tr;
use std::{
    borrow::{Borrow, Cow},
    cell::Cell,
    fmt,
    sync::Arc,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};

use crate::{
    scan::HiddenNames,
    state::{Territory, territory},
};

pub(crate) const CONFIG_FOLDER: &str = ".pitaya";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VaultPath(Arc<str>);

thread_local! {
    static HIDES_PATHS: Cell<bool> = const { Cell::new(false) };
}

/// Writes a text that must not tell how notes and folders are called, for example one with an error
/// that names them. Each [`VaultPath`] in it shows as `[hidden]`.
pub fn without_paths(write: impl FnOnce() -> String) -> String {
    let _hiding = Hiding(HIDES_PATHS.replace(true));
    write()
}

/// Ends also when a panic does. A thread that went on hiding would write `[hidden]` into files.
struct Hiding(bool);

impl Drop for Hiding {
    fn drop(&mut self) {
        HIDES_PATHS.set(self.0);
    }
}

impl VaultPath {
    fn shown(&self) -> &str {
        if HIDES_PATHS.get() {
            "[hidden]"
        } else {
            &self.0
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathError {
    #[error("{}", tr!("the path is empty"))]
    Empty,
    #[error("{}", tr!("{path:?} is an absolute path", path = .0))]
    Absolute(String),
    #[error("{}", tr!("{path:?} leaves the vault", path = .0))]
    Escapes(String),
    #[error("{}", tr!("{path:?} is not a valid path: {source}"))]
    Name { path: String, source: NameError },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileName(Box<str>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NameError {
    #[error("{}", tr!("the name is empty"))]
    Empty,
    #[error("{}", tr!("the name is reserved by the operating system"))]
    Reserved,
    #[error("{}", tr!("the name contains a character that is not supported on every platform"))]
    InvalidCharacter,
    #[error("{}", tr!("the name ends with a period or a space"))]
    TrailingPeriodOrSpace,
}

impl VaultPath {
    pub fn root() -> Self {
        Self(Arc::from(""))
    }

    pub fn parse(raw: &str) -> Result<Self, PathError> {
        let path = Self::root().resolve(raw)?;
        if path.is_root() {
            return Err(PathError::Empty);
        }
        Ok(path)
    }

    /// Resolves `relative` against this folder, so `..` may climb as far as the vault root.
    pub fn resolve(&self, relative: &str) -> Result<Self, PathError> {
        let normalized = nfc(relative);
        let bytes = normalized.as_bytes();
        let is_separator = |byte: &u8| matches!(byte, b'/' | b'\\');
        let has_drive = bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && bytes.get(2).is_some_and(is_separator);
        if has_drive || bytes.first().is_some_and(is_separator) {
            return Err(PathError::Absolute(relative.to_owned()));
        }

        let mut components: Vec<&str> = self.components().collect();
        for component in normalized.split(['/', '\\']) {
            match component {
                "" | "." => {}
                ".." => {
                    if components.pop().is_none() {
                        return Err(PathError::Escapes(relative.to_owned()));
                    }
                }
                name => {
                    check_storable(name).map_err(|source| PathError::Name {
                        path: relative.to_owned(),
                        source,
                    })?;
                    components.push(name);
                }
            }
        }
        Ok(Self(components.join("/").into()))
    }

    pub fn join(&self, name: &FileName) -> Self {
        self.child(&name.0)
    }

    pub(crate) fn child(&self, name: &str) -> Self {
        if self.is_root() {
            return Self(name.into());
        }
        Self(format!("{}/{name}", self.0).into())
    }

    /// The path of something found on disk below this folder, or `None` when its name has no
    /// `VaultPath` form.
    pub(crate) fn descendant_on_disk(&self, relative: &str) -> Option<Self> {
        if cfg!(windows) {
            return Some(self.child(&nfc(relative).replace('\\', "/")));
        }
        if relative.contains('\\') {
            return None;
        }
        Some(self.child(&nfc(relative)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn name(&self) -> &str {
        self.0.rsplit_once('/').map_or(&*self.0, |(_, name)| name)
    }

    pub fn split_extension(&self) -> (&str, Option<&str>) {
        let name = self.name();
        match name.rfind('.') {
            None | Some(0) => (name, None),
            Some(index) => (&name[..index], Some(&name[index + 1..])),
        }
    }

    pub fn is_markdown(&self) -> bool {
        self.split_extension()
            .1
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    }

    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        Some(Self(
            self.0
                .rsplit_once('/')
                .map_or("", |(parent, _)| parent)
                .into(),
        ))
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|component| !component.is_empty())
    }

    /// Whether the path is Pitaya's own folder or inside it, in any letter case, because common file
    /// systems ignore case.
    pub fn is_config(&self) -> bool {
        self.components()
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(CONFIG_FOLDER))
    }

    /// Whether a vault that leaves hidden files out reports what happens to a file here. It ignores
    /// its own bookkeeping too.
    pub fn is_followed(&self) -> bool {
        !self.is_root() && territory(self, HiddenNames::LeftOut) != Territory::Ignored
    }

    pub fn is_within(&self, folder: &Self) -> bool {
        folder.is_root() || strip_folder(&self.0, &folder.0).is_some()
    }
}

pub(crate) fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(index, _)| &path[..index])
}

pub(crate) fn strip_folder<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder)?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix('/')
}

pub(crate) fn nfc(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || is_nfc_quick(text.chars()) == IsNormalized::Yes {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.nfc().collect())
}

fn check_storable(name: &str) -> Result<(), NameError> {
    if cfg!(windows) {
        return check_portable(name);
    }
    if name.contains('\0') {
        return Err(NameError::InvalidCharacter);
    }
    Ok(())
}

fn check_portable(name: &str) -> Result<(), NameError> {
    if name.trim().is_empty() {
        return Err(NameError::Empty);
    }
    if matches!(name, "." | "..") || is_windows_device(name) {
        return Err(NameError::Reserved);
    }
    if name.contains(|character: char| {
        character < ' '
            || matches!(
                character,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            )
    }) {
        return Err(NameError::InvalidCharacter);
    }
    if name.ends_with(['.', ' ']) {
        return Err(NameError::TrailingPeriodOrSpace);
    }
    Ok(())
}

fn is_windows_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    if ["con", "prn", "aux", "nul"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
    {
        return true;
    }
    let Some((device, number)) = stem.split_at_checked(3) else {
        return false;
    };
    (device.eq_ignore_ascii_case("com") || device.eq_ignore_ascii_case("lpt"))
        && matches!(number.as_bytes(), [b'1'..=b'9'])
}

impl FileName {
    pub fn parse(raw: &str) -> Result<Self, NameError> {
        let name = nfc(raw);
        check_portable(&name)?;
        Ok(Self(name.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VaultPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.shown())
    }
}

impl fmt::Debug for VaultPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.shown(), formatter)
    }
}

impl AsRef<str> for VaultPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for VaultPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl Serialize for VaultPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for VaultPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Cow::<str>::deserialize(deserializer)?;
        Self::parse(&raw).map_err(de::Error::custom)
    }
}

/// How the file system that holds the vault compares names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaseRule {
    Sensitive,
    Insensitive,
}

/// A path in the form in which two spellings of one file are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PathKey(Arc<str>);

impl CaseRule {
    pub fn key(self, path: &VaultPath) -> PathKey {
        match self {
            Self::Sensitive => PathKey(path.0.clone()),
            Self::Insensitive => PathKey(fold_case(&path.0).into()),
        }
    }

    pub fn same_name(self, left: &str, right: &str) -> bool {
        left == right || self == Self::Insensitive && fold_case(left) == fold_case(right)
    }
}

impl PathKey {
    pub fn ancestors(&self) -> impl Iterator<Item = Self> {
        ancestors(&self.0).map(|ancestor| Self(ancestor.into()))
    }

    pub fn is_within(&self, folder: &Self) -> bool {
        strip_folder(&self.0, &folder.0).is_some()
    }
}

fn fold_case(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn parse(raw: &str) -> VaultPath {
        VaultPath::parse(raw).unwrap()
    }

    #[test]
    fn parse_normalizes_separators_and_dots() {
        for raw in [
            "a/b.md",
            "a//b.md",
            "./a/./b.md",
            "a\\b.md",
            "a/x/../b.md",
            "a/b.md/",
        ] {
            assert_eq!(parse(raw).as_str(), "a/b.md", "{raw}");
        }
    }

    #[test]
    fn parse_rejects_paths_outside_the_vault() {
        for raw in ["..", "../a", "a/../../b", "a\\..\\..\\b", "./../a"] {
            assert_eq!(VaultPath::parse(raw), Err(PathError::Escapes(raw.into())));
        }
        for raw in ["/etc/passwd", "\\\\server\\share", "C:\\notes", "c:/notes"] {
            assert_eq!(VaultPath::parse(raw), Err(PathError::Absolute(raw.into())));
        }
        for raw in ["", ".", "a/.."] {
            assert_eq!(VaultPath::parse(raw), Err(PathError::Empty));
        }
        assert!(matches!(
            VaultPath::parse("a\0b"),
            Err(PathError::Name { .. })
        ));
    }

    #[test]
    fn decomposed_and_composed_spellings_are_one_path() {
        assert_eq!(parse("cafe\u{301}.md"), parse("caf\u{e9}.md"));
    }

    #[test]
    fn resolve_climbs_from_the_folder_but_not_out_of_the_vault() {
        let folder = parse("a/b");
        assert_eq!(folder.resolve("../c.md").unwrap(), parse("a/c.md"));
        assert!(matches!(
            folder.resolve("../../../c.md"),
            Err(PathError::Escapes(_))
        ));
    }

    #[test]
    fn file_names_must_be_portable() {
        for name in ["note.md", ".hidden", "com10", "console.md", "Ação"] {
            assert!(FileName::parse(name).is_ok(), "{name}");
        }
        for (name, error) in [
            ("", NameError::Empty),
            (" ", NameError::Empty),
            ("..", NameError::Reserved),
            ("CON", NameError::Reserved),
            ("lpt1.md", NameError::Reserved),
            ("a/b", NameError::InvalidCharacter),
            ("a:b", NameError::InvalidCharacter),
            ("a\n", NameError::InvalidCharacter),
            ("a.", NameError::TrailingPeriodOrSpace),
        ] {
            assert_eq!(FileName::parse(name), Err(error), "{name:?}");
        }
    }

    #[test]
    fn keys_ignore_case_only_where_the_file_system_does() {
        let (upper, lower) = (parse("Σas/É.md"), parse("ςAS/é.md"));
        assert_eq!(
            CaseRule::Insensitive.key(&upper),
            CaseRule::Insensitive.key(&lower)
        );
        assert_ne!(
            CaseRule::Sensitive.key(&upper),
            CaseRule::Sensitive.key(&lower)
        );
    }
}
