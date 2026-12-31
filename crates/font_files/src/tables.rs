use ttf_parser::{Face, Tag};

pub(crate) const HEAD: Tag = Tag::from_bytes(b"head");

/// Each table once, by its tag.
pub(crate) fn tables_of(face: &Face) -> Vec<(Tag, Vec<u8>)> {
    let raw = face.raw_face();
    let mut tags: Vec<_> = raw
        .table_records
        .into_iter()
        .map(|record| record.tag)
        .collect();
    tags.sort();
    // Before any is copied, because a damaged font can name a large one thousands of times.
    tags.dedup();
    let tables = tags.into_iter();
    let tables = tables.filter_map(|tag| Some((tag, raw.table(tag)?.to_vec())));
    tables.collect()
}

pub(crate) fn short(table: &[u8], at: usize) -> Option<u16> {
    let bytes = table.get(at..at + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

pub(crate) fn long(table: &[u8], at: usize) -> Option<u32> {
    let bytes = table.get(at..at + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub(crate) fn put(table: &mut [u8], at: usize, value: u16) {
    if let Some(bytes) = table.get_mut(at..at + 2) {
        bytes.copy_from_slice(&value.to_be_bytes());
    }
}

pub(crate) fn write_font(kind: &[u8], tables: &[(Tag, Vec<u8>)]) -> Vec<u8> {
    const HEADER: usize = 12;
    const RECORD: usize = 16;
    /// What the sum of a whole font is taken from, and where the rest goes in `head`.
    const WHOLE: u32 = 0xB1B0_AFBA;
    const ADJUSTMENT: usize = 8;

    let count = tables.len();
    let power = count.max(1).ilog2();
    let range = 16 << power;
    let mut font = kind.to_vec();
    for value in [count, range, power as usize, count * 16 - range] {
        font.extend((value as u16).to_be_bytes());
    }
    let mut at = HEADER + count * RECORD;
    let mut head = None;
    for (tag, table) in tables {
        let mut sum = checksum(table);
        if *tag == HEAD && table.len() >= ADJUSTMENT + 4 {
            head = Some(at + ADJUSTMENT);
            let old = &table[ADJUSTMENT..ADJUSTMENT + 4];
            sum = sum.wrapping_sub(checksum(old));
        }
        font.extend(tag.to_bytes());
        for value in [sum, at as u32, table.len() as u32] {
            font.extend(value.to_be_bytes());
        }
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        font.extend(table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    if let Some(head) = head {
        font[head..head + 4].fill(0);
        let rest = WHOLE.wrapping_sub(checksum(&font));
        font[head..head + 4].copy_from_slice(&rest.to_be_bytes());
    }
    font
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}
