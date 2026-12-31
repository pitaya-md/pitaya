use std::{borrow::Cow, fmt, string::FromUtf8Error, sync::Arc};

use crate::{path::VaultPath, snapshot::FileStamp};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(blake3::Hash);

impl Revision {
    pub fn of(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes))
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub path: VaultPath,
    pub text: Arc<str>,
    pub revision: Revision,
    pub stamp: FileStamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blob {
    pub path: VaultPath,
    pub bytes: Vec<u8>,
    pub revision: Revision,
    pub stamp: FileStamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub path: VaultPath,
    pub revision: Revision,
}

const BYTE_ORDER_MARK: &str = "\u{feff}";

/// The text of a file without its byte order mark, which belongs to the encoding.
pub fn decode(bytes: Vec<u8>) -> Result<Arc<str>, FromUtf8Error> {
    let text = String::from_utf8(bytes)?;
    Ok(text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&text).into())
}

/// Encodes `text` as `current` is: with its byte order mark, and with CRLF endings when every line
/// of `current` has them. Editors see neither, and a save must not change them.
pub fn encode_like<'a>(current: &[u8], text: &'a str) -> Cow<'a, [u8]> {
    let has_mark = current.starts_with(BYTE_ORDER_MARK.as_bytes());
    let has_crlf = uses_only_crlf(current);
    if !has_mark && !has_crlf {
        return Cow::Borrowed(text.as_bytes());
    }
    let mut bytes = Vec::with_capacity(BYTE_ORDER_MARK.len() + text.len() + text.len() / 32);
    if has_mark {
        bytes.extend_from_slice(BYTE_ORDER_MARK.as_bytes());
    }
    if !has_crlf {
        bytes.extend_from_slice(text.as_bytes());
        return Cow::Owned(bytes);
    }
    let mut previous = 0;
    for &byte in text.as_bytes() {
        if byte == b'\n' && previous != b'\r' {
            bytes.push(b'\r');
        }
        bytes.push(byte);
        previous = byte;
    }
    Cow::Owned(bytes)
}

fn uses_only_crlf(bytes: &[u8]) -> bool {
    let mut previous = 0;
    let mut has_line = false;
    for &byte in bytes {
        if byte == b'\n' {
            if previous != b'\r' {
                return false;
            }
            has_line = true;
        }
        previous = byte;
    }
    has_line
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn crlf_notes_stay_crlf() {
        let kept = |current: &str, text| {
            String::from_utf8(encode_like(current.as_bytes(), text).into_owned()).unwrap()
        };
        assert_eq!(kept("a\r\nb\r\n", "a\nc\n"), "a\r\nc\r\n");
        assert_eq!(kept("a\r\n", "a\r\nb\n"), "a\r\nb\r\n");
        assert_eq!(kept("a\n", "a\nb\n"), "a\nb\n");
        assert_eq!(kept("a\r\nb\n", "a\r\nc\n"), "a\r\nc\n");
        assert_eq!(kept("a", "a\nb"), "a\nb");
    }
}
