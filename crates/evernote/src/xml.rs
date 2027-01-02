//! Goes through an XML file piece by piece.

use language::tr;
use std::{
    io::{self, BufRead, Read},
    ops::Range,
};

use quick_xml::{
    Reader,
    escape::resolve_predefined_entity,
    events::{BytesRef, Event},
};

/// The longest text that is read at once. Evernote has no note as large as this with all of its
/// attachments.
const LARGEST_PIECE: u64 = 512 << 20;

#[derive(Debug, thiserror::Error)]
pub(crate) enum XmlError {
    #[error(transparent)]
    Xml(#[from] quick_xml::Error),
    #[error("{}", tr!("it ends in the middle of a note"))]
    Cut,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Stops a file from filling the memory with a single piece.
struct Limited<R> {
    reader: R,
    left: u64,
}

impl<R: BufRead> BufRead for Limited<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.left == 0 {
            return Err(io::Error::other(tr!("a part of it is too large").as_str()));
        }
        let bytes = self.reader.fill_buf()?;
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        Ok(&bytes[..bytes.len().min(most)])
    }

    fn consume(&mut self, count: usize) {
        self.left = self.left.saturating_sub(count as u64);
        self.reader.consume(count);
    }
}

impl<R: BufRead> Read for Limited<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.fill_buf()?.read(buffer)?;
        self.consume(count);
        Ok(count)
    }
}

pub(crate) struct Xml<R> {
    reader: Reader<Limited<R>>,
    buffer: Vec<u8>,
    /// Where `reader` began in the file.
    start: u64,
}

/// What an element has in it.
pub(crate) enum Part<'a> {
    Element(&'a str),
    Text(&'a str),
}

impl<R: BufRead> Xml<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self::starting_at(reader, 0)
    }

    /// `reader` goes on from `start` in its file, at the beginning of an element.
    pub(crate) fn starting_at(reader: R, start: u64) -> Self {
        let mut reader = Reader::from_reader(Limited { reader, left: 0 });
        reader.config_mut().allow_dangling_amp = true;
        Self {
            reader,
            buffer: Vec::new(),
            start,
        }
    }

    pub(crate) fn position(&self) -> u64 {
        self.start + self.reader.buffer_position()
    }

    /// Gives what is in an element that just began to `read`, which goes to the end of each element
    /// that it gets. Returns where its content is in the file.
    pub(crate) fn content(
        &mut self,
        mut read: impl FnMut(&mut Self, Part<'_>) -> Result<(), XmlError>,
    ) -> Result<Range<u64>, XmlError> {
        let start = self.position();
        loop {
            let end = self.position();
            self.reader.get_mut().left = LARGEST_PIECE;
            let mut buffer = std::mem::take(&mut self.buffer);
            buffer.clear();
            match self.reader.read_event_into(&mut buffer)? {
                Event::Start(element) => {
                    let name = element.local_name().as_ref().to_owned();
                    drop(element);
                    self.buffer = buffer;
                    read(self, Part::Element(&name))?;
                    continue;
                }
                Event::End(_) => {
                    self.buffer = buffer;
                    return Ok(start..end);
                }
                Event::Eof => return Err(XmlError::Cut),
                Event::Text(text) => read(self, Part::Text(&text))?,
                Event::CData(text) => read(self, Part::Text(&text))?,
                Event::GeneralRef(reference) => read(self, Part::Text(&resolved(&reference)))?,
                _ => {}
            }
            self.buffer = buffer;
        }
    }

    /// The text of an element that just began.
    pub(crate) fn text(&mut self) -> Result<String, XmlError> {
        let mut text = String::new();
        self.content(|xml, part| match part {
            Part::Element(_) => xml.skip(),
            Part::Text(part) => {
                text.push_str(part);
                Ok(())
            }
        })?;
        Ok(text)
    }

    pub(crate) fn skip(&mut self) -> Result<(), XmlError> {
        let mut depth = 0_usize;
        loop {
            self.buffer.clear();
            self.reader.get_mut().left = LARGEST_PIECE;
            match self.reader.read_event_into(&mut self.buffer)? {
                Event::Start(_) => depth += 1,
                Event::End(_) if depth == 0 => return Ok(()),
                Event::End(_) => depth -= 1,
                Event::Eof => return Err(XmlError::Cut),
                _ => {}
            }
        }
    }

    /// The text up to the end of what is read.
    pub(crate) fn rest(&mut self) -> Result<String, XmlError> {
        let mut text = String::new();
        loop {
            self.buffer.clear();
            self.reader.get_mut().left = LARGEST_PIECE;
            match self.reader.read_event_into(&mut self.buffer)? {
                Event::Text(part) => text.push_str(&part),
                Event::CData(part) => text.push_str(&part),
                Event::GeneralRef(reference) => text.push_str(&resolved(&reference)),
                Event::Eof => return Ok(text),
                _ => {}
            }
        }
    }

    /// Goes to the next element at the top, and gives its name.
    pub(crate) fn first(&mut self) -> Result<Option<String>, XmlError> {
        loop {
            self.buffer.clear();
            self.reader.get_mut().left = LARGEST_PIECE;
            match self.reader.read_event_into(&mut self.buffer)? {
                Event::Start(element) => return Ok(Some(element.local_name().as_ref().to_owned())),
                Event::Eof => return Ok(None),
                _ => {}
            }
        }
    }
}

/// The character that a reference means. One that the file defines itself stays as it is written.
fn resolved(reference: &BytesRef<'_>) -> String {
    if let Ok(Some(character)) = reference.resolve_char_ref() {
        return character.to_string();
    }
    match resolve_predefined_entity(reference) {
        Some(text) => text.to_owned(),
        None => format!("&{};", &**reference),
    }
}
