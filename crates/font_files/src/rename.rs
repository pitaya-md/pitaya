use std::borrow::Cow;

use ttf_parser::{Face, Tag, name_id};

use crate::{
    FontError, FontFile,
    tables::{HEAD, put, short, tables_of, write_font},
};

/// What the app knows a font by, whatever its file calls it.
#[derive(Clone, Debug)]
pub struct Naming<'a> {
    pub family: &'a str,
    /// Tells it from every other font, in letters, digits and hyphens.
    pub unique: &'a str,
    /// `None` keeps what the file says, for a font that holds many weights.
    pub weight: Option<u16>,
    pub is_italic: bool,
}

const SIGNATURE: Tag = Tag::from_bytes(b"DSIG");
const NAME: Tag = Tag::from_bytes(b"name");
const STYLE: Tag = Tag::from_bytes(b"OS/2");
const POST: Tag = Tag::from_bytes(b"post");

const BOLD: u16 = 700;
/// The names that say which family a font is of, and those of variations of it.
const OWN_NAMES: [u16; 10] = [
    name_id::FAMILY,
    name_id::SUBFAMILY,
    name_id::UNIQUE_ID,
    name_id::FULL_NAME,
    name_id::POST_SCRIPT_NAME,
    name_id::TYPOGRAPHIC_FAMILY,
    name_id::TYPOGRAPHIC_SUBFAMILY,
    name_id::COMPATIBLE_FULL,
    name_id::WWS_FAMILY,
    name_id::WWS_SUBFAMILY,
];

impl FontFile {
    /// The same font under another name.
    pub fn renamed(&self, naming: &Naming) -> Result<Self, FontError> {
        let face = Face::parse(&self.bytes, 0).map_err(|_| FontError::Broken)?;
        let mut tables = tables_of(&face);
        tables.retain(|(tag, _)| ![SIGNATURE, NAME].contains(tag));
        tables.push((NAME, name_table(&face, naming)?));
        for (tag, table) in &mut tables {
            match *tag {
                STYLE => set_style(table, naming),
                HEAD => set_head(table, naming),
                POST => set_slant(table, naming),
                _ => {}
            }
        }
        tables.sort_by_key(|(tag, _)| *tag);
        // What a damaged font got through with the first time may be gone now.
        Self::read(write_font(&self.bytes[..4], &tables))
    }
}

fn set_style(table: &mut [u8], naming: &Naming) {
    const WEIGHT: usize = 4;
    const SELECTION: usize = 62;
    const ITALIC: u16 = 1;
    const IS_BOLD: u16 = 1 << 5;
    const REGULAR: u16 = 1 << 6;
    const OBLIQUE: u16 = 1 << 9;
    if let Some(weight) = naming.weight {
        put(table, WEIGHT, weight);
    }
    let Some(old) = short(table, SELECTION) else {
        return;
    };
    let mut selection = old & !(ITALIC | OBLIQUE);
    if naming.is_italic {
        selection |= ITALIC;
    }
    if let Some(weight) = naming.weight {
        selection &= !(IS_BOLD | REGULAR);
        if weight == BOLD {
            selection |= IS_BOLD;
        } else if !naming.is_italic {
            selection |= REGULAR;
        }
    }
    put(table, SELECTION, selection);
}

fn set_head(table: &mut [u8], naming: &Naming) {
    const STYLE: usize = 44;
    let is_bold = naming.weight == Some(BOLD);
    put(
        table,
        STYLE,
        u16::from(is_bold) | u16::from(naming.is_italic) << 1,
    );
}

/// Some systems take any slant for italic.
fn set_slant(table: &mut [u8], naming: &Naming) {
    const ANGLE: std::ops::Range<usize> = 4..8;
    if !naming.is_italic
        && let Some(angle) = table.get_mut(ANGLE)
    {
        angle.fill(0);
    }
}

struct Record<'a> {
    /// The platform, the encoding, the language and which name it is.
    key: [u16; 4],
    text: Cow<'a, [u8]>,
}

fn name_table(face: &Face, naming: &Naming) -> Result<Vec<u8>, FontError> {
    const WINDOWS: [u16; 3] = [3, 1, 0x409];
    const MAC: [u16; 3] = [1, 0, 0];
    /// From here on a language is told by a name in the table.
    const NAMED_LANGUAGE: u16 = 0x8000;

    let style = match (naming.weight == Some(BOLD), naming.is_italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    };
    let weight = naming.weight.map(|weight| format!("{weight} "));
    let detailed = format!("{}{style}", weight.unwrap_or_default());
    let full = format!("{} {detailed}", naming.family);
    let own = [
        (name_id::FAMILY, naming.family),
        (name_id::SUBFAMILY, style),
        (name_id::UNIQUE_ID, naming.unique),
        (name_id::FULL_NAME, &full),
        (name_id::POST_SCRIPT_NAME, naming.unique),
        (name_id::TYPOGRAPHIC_FAMILY, naming.family),
        (name_id::TYPOGRAPHIC_SUBFAMILY, &detailed),
    ];
    let mut records = Vec::new();
    for (id, text) in own {
        let [platform, encoding, language] = WINDOWS;
        records.push(Record {
            key: [platform, encoding, language, id],
            text: text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        });
        let [platform, encoding, language] = MAC;
        records.push(Record {
            key: [platform, encoding, language, id],
            text: text.as_bytes().into(),
        });
    }
    // Fonts with variations name them here, and are not valid without.
    let others = face.names().into_iter();
    let others = others.filter(|name| !OWN_NAMES.contains(&name.name_id));
    let others = others.filter(|name| name.language_id < NAMED_LANGUAGE);
    records.extend(others.map(|name| Record {
        key: [
            name.platform_id as u16,
            name.encoding_id,
            name.language_id,
            name.name_id,
        ],
        text: name.name.into(),
    }));
    records.sort_by_key(|record| record.key);
    write_names(&records)
}

/// Fails when there are more names than their table can point at.
fn write_names(records: &[Record]) -> Result<Vec<u8>, FontError> {
    const HEADER: usize = 6;
    const RECORD: usize = 12;
    let short = |number: usize| u16::try_from(number).map_err(|_| FontError::Broken);
    let count = short(records.len())?;
    let start = short(HEADER + records.len() * RECORD)?;
    let mut table: Vec<u8> = Vec::new();
    for value in [0, count, start] {
        table.extend(value.to_be_bytes());
    }
    let mut texts: Vec<u8> = Vec::new();
    for record in records {
        let place = [short(record.text.len())?, short(texts.len())?];
        for value in record.key.into_iter().chain(place) {
            table.extend(value.to_be_bytes());
        }
        texts.extend(record.text.iter());
    }
    table.extend(texts);
    Ok(table)
}
