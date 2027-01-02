use language::tr;
use std::io;

use base64ct::{Base64Unpadded, Encoding};

const CHUNK: usize = 4 * 4096;

/// Decodes Base64 that comes in pieces, with line breaks and whatever else is not a part of it.
#[derive(Default)]
pub(crate) struct Decoder {
    waiting: Vec<u8>,
    bytes: Vec<u8>,
    /// Inside of a reference such as `&#13;`, which some files have at the end of each line.
    is_reference: bool,
}

impl Decoder {
    pub(crate) fn push(
        &mut self,
        text: &[u8],
        mut write: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        for byte in text {
            match byte {
                b'&' => self.is_reference = true,
                b';' => self.is_reference = false,
                _ if self.is_reference => {}
                b'+' | b'/' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => {
                    self.waiting.push(*byte);
                    if self.waiting.len() == CHUNK {
                        self.decode(&mut write)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn finish(
        mut self,
        mut write: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.decode(&mut write)
    }

    fn decode(&mut self, write: &mut impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        self.bytes.resize(CHUNK, 0);
        let bytes = Base64Unpadded::decode(&self.waiting, &mut self.bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                tr!("its data is damaged").as_str(),
            )
        })?;
        write(bytes)?;
        self.waiting.clear();
        Ok(())
    }
}
