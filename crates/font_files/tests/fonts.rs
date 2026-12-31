//! The font has a box for each basic letter and digit, a hundred units wide at weight 300 and two
//! hundred at 700.

use font_files::{FontError, FontFile, Format, MOST_BYTES, Naming};
use ttf_parser::Face;

const BOXES: &[u8] = include_bytes!("boxes.woff2");

#[test]
fn a_damaged_empty_or_huge_font_is_refused() {
    let font = FontFile::unpack(BOXES.to_vec()).unwrap();
    assert_eq!(font.format(), Format::TrueType);
    assert_eq!(FontFile::read(BOXES.to_vec()), Err(FontError::Broken));
    let half = BOXES[..BOXES.len() / 2].to_vec();
    assert_eq!(FontFile::unpack(half), Err(FontError::Broken));
    let huge = [BOXES, &vec![0; MOST_BYTES]].concat();
    assert_eq!(FontFile::unpack(huge), Err(FontError::TooLarge));

    // What the header says that the unpacked font takes.
    let mut swells = BOXES.to_vec();
    swells[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(FontFile::unpack(swells), Err(FontError::TooLarge));

    let mut packed = b"wOFF".to_vec();
    packed.resize(44, 0);
    packed[13] = 1;
    packed.extend(
        [
            b"glyf".as_slice(),
            &[0; 8],
            &u32::MAX.to_be_bytes(),
            &[0; 4],
        ]
        .concat(),
    );
    assert_eq!(FontFile::unpack(packed), Err(FontError::TooLarge));

    let mut without_letters = font.into_bytes();
    let cmap = without_letters.windows(4).position(|tag| tag == b"cmap");
    without_letters[cmap.unwrap()] = b'x';
    assert_eq!(
        FontFile::read(without_letters),
        Err(FontError::LacksLetters)
    );
}

/// A font with these tables besides those of the boxes, which it has once more for each name.
fn with_tables(extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let font = FontFile::unpack(BOXES.to_vec()).expect("the boxes are a font");
    let raw = *Face::parse(font.bytes(), 0)
        .expect("the boxes are a font")
        .raw_face();
    let own = raw.table_records.into_iter();
    let own = own.filter_map(|record| Some((record.tag.to_bytes(), raw.table(record.tag)?)));
    let own = own.filter(|(tag, _)| extra.iter().all(|(name, _)| *name != tag));
    let mut tables: Vec<_> = own
        .chain(extra.iter().map(|(tag, table)| (**tag, *table)))
        .collect();
    tables.sort_by_key(|(tag, _)| *tag);
    let mut bytes = [
        [0, 1, 0, 0].as_slice(),
        &(tables.len() as u16).to_be_bytes(),
        &[0; 6][..],
    ]
    .concat();
    let mut at = 12 + tables.len() * 16;
    for (tag, table) in &tables {
        bytes.extend(tag);
        for value in [0, at, table.len()] {
            bytes.extend((value as u32).to_be_bytes());
        }
        at += table.len();
    }
    bytes.extend(tables.into_iter().flat_map(|(_, table)| table));
    bytes
}

#[test]
fn a_font_made_to_break_the_app_is_refused_or_stays_small() {
    let naming = Naming {
        family: "Ours",
        unique: "Ours-1",
        weight: Some(400),
        is_italic: false,
    };

    // More names than their table can point at, without any text.
    let count = 5_500_u16;
    let mut names = [0, count, 6].map(u16::to_be_bytes).concat();
    for id in 0..count {
        names.extend([3, 1, 0x409, 256 + id, 0, 0].map(u16::to_be_bytes).concat());
    }
    let font = FontFile::read(with_tables(&[(b"name", &names)])).unwrap();
    assert_eq!(font.renamed(&naming), Err(FontError::Broken));

    // One large table that thousands of others share a name with.
    let large = vec![0; 1 << 20];
    let mut tables: Vec<(&[u8; 4], &[u8])> = vec![(b"zzzz", &[]); 4_000];
    tables.extend(vec![(b"zzzz", large.as_slice()); 20]);
    let bytes = with_tables(&tables);
    let size = bytes.len();
    let font = FontFile::read(bytes).unwrap();
    assert!(font.renamed(&naming).unwrap().bytes().len() < size);
}

#[test]
fn a_font_that_would_take_forever_to_draw_is_refused() {
    // Two and twelve calls in each program, eight programs deep.
    let calls = FontFile::read(include_bytes!("calls.otf").to_vec()).unwrap();
    assert_eq!(calls.format(), Format::OpenType);
    let endless = include_bytes!("endless.otf").to_vec();
    assert_eq!(FontFile::read(endless), Err(FontError::Broken));

    // Each glyph but the first is made of `count` times the one that is `back` before it.
    let made_of_others = |count: usize, back: u16| {
        let boxes = FontFile::unpack(BOXES.to_vec()).unwrap();
        let glyphs = Face::parse(boxes.bytes(), 0).unwrap().number_of_glyphs();
        let outlines = [1_u16, 0, 0, 100, 100, 1, 0, 0x0101, 0, 100, 0, 100];
        let mut outlines = outlines.map(u16::to_be_bytes).concat();
        let mut places = [0, outlines.len() as u16 / 2]
            .map(u16::to_be_bytes)
            .concat();
        for glyph in 1..glyphs {
            outlines.extend([0xFFFF, 0, 0, 100, 100].map(u16::to_be_bytes).concat());
            for part in 1..=count {
                let more = if part < count { 1 << 5 } else { 0 };
                let part = [more | 2, (glyph % 6).max(back) - back, 0];
                outlines.extend(part.map(u16::to_be_bytes).concat());
            }
            places.extend((outlines.len() as u16 / 2).to_be_bytes());
        }
        FontFile::read(with_tables(&[(b"glyf", &outlines), (b"loca", &places)]))
    };
    assert!(made_of_others(2, 1).is_ok());
    assert_eq!(made_of_others(40, 1), Err(FontError::Broken));
    assert_eq!(made_of_others(1, 0), Err(FontError::Broken));
}
