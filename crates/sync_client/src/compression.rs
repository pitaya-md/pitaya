use std::io::{Read, Write};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};

use crate::Result;

pub(crate) fn compressed(content: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    match encoder.write_all(content).and_then(|()| encoder.finish()) {
        Ok(compressed) => compressed,
        Err(error) => unreachable!("writing to memory does not fail: {error}"),
    }
}

/// Reads up to `limit` bytes, because a small file can become a huge one.
pub(crate) fn decompressed(content: &[u8], limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    GzDecoder::new(content)
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|_| sync::CryptoError::Rejected)?;
    Ok(bytes)
}
