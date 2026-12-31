use crate::{
    FontError, MOST_BYTES,
    tables::{long, short},
};

/// Where the header of both formats says how large the font inside is.
const UNPACKED_SIZE: usize = 16;
const TABLE_COUNT: usize = 12;

/// Leaves what is not packed as it is.
pub(crate) fn unpack(bytes: Vec<u8>) -> Result<Vec<u8>, FontError> {
    let font = match bytes.get(..4) {
        Some(b"wOFF") => {
            check_size(woff_size(&bytes)?)?;
            wuff::decompress_woff1(&bytes)
        }
        Some(b"wOF2") => {
            check_size(u64::from(
                long(&bytes, UNPACKED_SIZE).ok_or(FontError::Broken)?,
            ))?;
            wuff::decompress_woff2(&bytes)
        }
        _ => return Ok(bytes),
    };
    font.map_err(|_| FontError::Broken)
}

fn check_size(size: u64) -> Result<(), FontError> {
    match size <= MOST_BYTES as u64 {
        true => Ok(()),
        false => Err(FontError::TooLarge),
    }
}

/// What the tables of a WOFF take once unpacked. The size in its header is only a hint.
fn woff_size(bytes: &[u8]) -> Result<u64, FontError> {
    const HEADER: usize = 44;
    const ENTRY: usize = 20;
    const SIZE_IN_ENTRY: usize = 12;
    let count = short(bytes, TABLE_COUNT).ok_or(FontError::Broken)?;
    let sizes = (0..usize::from(count))
        .map(|table| long(bytes, HEADER + table * ENTRY + SIZE_IN_ENTRY).map(u64::from));
    sizes.sum::<Option<u64>>().ok_or(FontError::Broken)
}
