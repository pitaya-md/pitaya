//! The fonts that a theme brings, as files.

use language::tr;
use std::{collections::HashSet, fmt::Write, fs::File, io::Read, path::Path};

use css::{FontFace, FontFamily, FontSource, Stylesheet};
use font_files::{FontError, FontFile, MOST_BYTES, MOST_BYTES_OF_THEME, MOST_FILES};

use super::data_url;

const FOLDER: &str = "fonts";

/// A family that a theme uses and that did not come along whole.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeftOutFont {
    pub family: String,
    pub reason: FontReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, thiserror::Error)]
pub enum FontReason {
    #[error("{}", tr!("the files are not in the theme"))]
    Missing,
    #[error("{}", tr!("the theme takes it from the internet"))]
    Online,
    #[error("{}", tr!("what the theme has is damaged or not a font"))]
    Broken,
    #[error("{}", tr!("what the theme has is too large"))]
    TooLarge,
    #[error("{}", tr!("what the theme has lacks the basic letters and digits"))]
    LacksLetters,
    #[error("{}", tr!("the theme has too many files of fonts"))]
    TooMany,
}

impl From<FontError> for FontReason {
    fn from(error: FontError) -> Self {
        match error {
            FontError::Broken => Self::Broken,
            FontError::TooLarge => Self::TooLarge,
            FontError::LacksLetters => Self::LacksLetters,
        }
    }
}

#[derive(Default)]
pub(super) struct Fonts {
    /// Their paths in the folder of the theme.
    pub files: Vec<(String, Vec<u8>)>,
    pub left_out: Vec<LeftOutFont>,
}

/// Takes out the fonts that the converted stylesheets use, and lets each of them know where they
/// are. `folder` is that of the theme for Obsidian.
pub(super) fn take(source: &str, folder: &Path, stylesheets: &mut [String; 2]) -> Fonts {
    let sheet = Stylesheet::parse("theme.css", source);
    let mut fonts = Fonts::default();
    let mut rules = [String::new(), String::new()];
    let (mut size, mut came) = (0, HashSet::new());
    let mut left_out = Vec::new();
    for face in sheet.font_faces() {
        let uses = stylesheets
            .each_ref()
            .map(|stylesheet| names(stylesheet, &face.family));
        if uses == [false, false] {
            continue;
        }
        let font = match read(face, folder) {
            Ok(_) if fonts.files.len() == MOST_FILES => Err(FontReason::TooMany),
            Ok(Some(font)) if size + font.bytes().len() > MOST_BYTES_OF_THEME => {
                Err(FontReason::TooLarge)
            }
            font => font,
        };
        let font = match font {
            Ok(Some(font)) => font,
            Ok(None) => continue,
            Err(reason) => {
                left_out.push((&face.family, reason));
                continue;
            }
        };
        size += font.bytes().len();
        came.insert(face.family.to_lowercase());
        let number = fonts.files.len() + 1;
        let extension = font.format().extension();
        let path = format!("{FOLDER}/{}-{number}.{extension}", slug(&face.family));
        for (rules, _) in rules.iter_mut().zip(uses).filter(|(_, uses)| *uses) {
            rules.push_str(&rule(face, &path));
        }
        fonts.files.push((path, font.into_bytes()));
    }
    for (stylesheet, rules) in stylesheets.iter_mut().zip(rules) {
        stylesheet.insert_str(0, &rules);
    }
    let mut known = HashSet::new();
    for (family, reason) in left_out {
        // A font often comes in parts, one for each script. The one with the letters is enough.
        let is_part = matches!(
            reason,
            FontReason::LacksLetters | FontReason::Missing | FontReason::Online
        );
        let is_enough = is_part && came.contains(&family.to_lowercase());
        let left_out = LeftOutFont {
            family: family.to_string(),
            reason,
        };
        if !is_enough && known.insert(left_out.clone()) {
            fonts.left_out.push(left_out);
        }
    }
    fonts
}

/// The first source that has the font. `None` when the rule only names fonts of the computer.
fn read(face: &FontFace, folder: &Path) -> Result<Option<FontFile>, FontReason> {
    let mut problem = None;
    for source in &face.sources {
        let FontSource::Url(address) = source else {
            continue;
        };
        let font = bytes(address, folder).and_then(|bytes| Ok(FontFile::unpack(bytes)?));
        match font {
            Ok(font) => return Ok(Some(font)),
            Err(reason) => problem = problem.max(Some(reason)),
        }
    }
    problem.map_or(Ok(None), Err)
}

fn bytes(address: &str, folder: &Path) -> Result<Vec<u8>, FontReason> {
    let has_start = |start: &str| {
        let own = address.get(..start.len());
        own.is_some_and(|own| own.eq_ignore_ascii_case(start))
    };
    if has_start("data:") {
        return data_url::read(address).ok_or(FontReason::Broken);
    }
    if has_start("http:") || has_start("https:") || address.starts_with("//") {
        return Err(FontReason::Online);
    }
    let end = address.find(['?', '#']).unwrap_or(address.len());
    let location = folder.join(&address[..end]);
    // This follows links, so what one leads to is seen for what it is.
    let place = location.canonicalize().ok().zip(folder.canonicalize().ok());
    let place = place.filter(|(file, folder)| file.starts_with(folder) && file.is_file());
    let (location, _) = place.ok_or(FontReason::Missing)?;
    let mut bytes = Vec::new();
    let file = File::open(location).map_err(|_| FontReason::Missing)?;
    file.take(MOST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FontReason::Missing)?;
    Ok(bytes)
}

fn rule(face: &FontFace, path: &str) -> String {
    let (first, last) = (face.weight.start(), face.weight.end());
    let mut rule = String::from("@font-face {\n");
    // Writing to a `String` cannot fail.
    writeln!(
        rule,
        "\tfont-family: {};",
        FontFamily::Named(face.family.clone())
    )
    .ok();
    writeln!(rule, "\tsrc: url(\"{path}\");").ok();
    if first != last {
        writeln!(rule, "\tfont-weight: {first} {last};").ok();
    } else if *first != 400. {
        writeln!(rule, "\tfont-weight: {first};").ok();
    }
    if face.is_italic {
        rule.push_str("\tfont-style: italic;\n");
    }
    rule.push_str("}\n");
    rule
}

/// Whether a stylesheet that Pitaya wrote has this family in one of its lists.
fn names(stylesheet: &str, family: &str) -> bool {
    let (stylesheet, family) = (stylesheet.to_lowercase(), family.to_lowercase());
    let is_edge = |letter: Option<char>| {
        !letter.is_some_and(|letter| letter.is_alphanumeric() || "-_".contains(letter))
    };
    let mut found = stylesheet.match_indices(&family);
    found.any(|(at, _)| {
        is_edge(stylesheet[..at].chars().next_back())
            && is_edge(stylesheet[at + family.len()..].chars().next())
    })
}

fn slug(family: &str) -> String {
    let words = family.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    match words.join("-").to_ascii_lowercase() {
        slug if slug.is_empty() => "font".to_owned(),
        slug => slug.chars().take(40).collect(),
    }
}
