//! What goes through the pipes: a header in JSON, and the bytes of a file or a picture.

use crate::{
    outline::OutlineEntry,
    page::{PageSize, PageText, PixelSize},
};
use language::tr;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};

/// The longest header. The text of a page is in one.
const MAX_HEADER: usize = 64 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Request {
    /// The first one. The bytes of the file follow.
    Open {
        password: String,
    },
    Draw {
        page: usize,
        size: PixelSize,
    },
    Text {
        page: usize,
    },
    Outline,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Reply {
    Opened {
        pages: Vec<PageSize>,
    },
    /// The picture follows, with blue, green, red and alpha for each pixel.
    Drawn {
        size: PixelSize,
    },
    Text(PageText),
    Outline(Vec<OutlineEntry>),
    Failed(Failure),
}

/// Why the child could not do what it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Failure {
    #[error("{}", tr!("this file is damaged, or it is not a PDF"))]
    Damaged,
    #[error("{}", tr!("this file needs a password"))]
    NeedsPassword,
    #[error("{}", tr!("this file is encrypted in a way that Pitaya cannot read"))]
    UnknownEncryption,
    #[error("{}", tr!("this page cannot be read"))]
    Page,
    #[error("{}", tr!("the outline cannot be read"))]
    Outline,
    #[error(
        "{}", tr!("this computer cannot keep a PDF file away from your other files, so Pitaya \
                   does not open it"))]
    Unprotected,
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

pub(crate) fn write_frame(
    output: &mut impl Write,
    header: &impl Serialize,
    body: &[u8],
) -> io::Result<()> {
    let header = serde_json::to_vec(header)?;
    output.write_all(&(header.len() as u64).to_le_bytes())?;
    output.write_all(&(body.len() as u64).to_le_bytes())?;
    output.write_all(&header)?;
    output.write_all(body)?;
    output.flush()
}

/// Reads a header and what follows it, when that is no longer than `max_body`.
pub(crate) fn read_frame<T: DeserializeOwned>(
    input: &mut impl Read,
    max_body: usize,
) -> io::Result<(T, Vec<u8>)> {
    let mut lengths = [0; 16];
    input.read_exact(&mut lengths)?;
    let (header, body) = lengths.split_at(8);
    let length = |bytes: &[u8], max: usize| {
        let length = bytes.try_into().map(u64::from_le_bytes).map_err(invalid)?;
        let length = usize::try_from(length).map_err(invalid)?;
        (length <= max)
            .then_some(length)
            .ok_or_else(|| invalid("a part of the message is too long"))
    };
    let (header, body) = (length(header, MAX_HEADER)?, length(body, max_body)?);
    let header = serde_json::from_slice(&read_exactly(input, header)?)?;
    Ok((header, read_exactly(input, body)?))
}

fn read_exactly(input: &mut impl Read, length: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(length as u64).read_to_end(&mut bytes)?;
    if bytes.len() < length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}
