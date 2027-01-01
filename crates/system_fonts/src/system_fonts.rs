//! The fonts of the system for words in SVG.

use std::sync::{Arc, LazyLock};

use usvg::fontdb::{Database, Family, Query};

type SetFamily = fn(&mut Database, String);

/// What stands in for the generic families, from the best one on.
const SANS_SERIF: &[&str] = &[
    "Helvetica",
    "Roboto",
    "Arial",
    "Liberation Sans",
    "Noto Sans",
    "DejaVu Sans",
];
const SERIF: &[&str] = &[
    "Times New Roman",
    "Liberation Serif",
    "Noto Serif",
    "DejaVu Serif",
];
const MONOSPACE: &[&str] = &[
    "Menlo",
    "Courier New",
    "Liberation Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
];

/// They are looked for once, when the first words come.
pub fn system_fonts() -> Arc<Database> {
    static FONTS: LazyLock<Arc<Database>> = LazyLock::new(|| {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        #[cfg(target_os = "android")]
        fonts.load_fonts_dir("/system/fonts");
        #[cfg(target_os = "ios")]
        fonts.load_fonts_dir("/System/Library/Fonts");
        settle(&mut fonts);
        Arc::new(fonts)
    });
    FONTS.clone()
}

/// Makes each generic family a font that is there. Linux can name one that is not, and words in it
/// would not show.
fn settle(fonts: &mut Database) {
    let families: [(Family, &[&str], SetFamily); 5] = [
        (
            Family::SansSerif,
            SANS_SERIF,
            Database::set_sans_serif_family,
        ),
        (Family::Serif, SERIF, Database::set_serif_family),
        (Family::Monospace, MONOSPACE, Database::set_monospace_family),
        (Family::Cursive, SANS_SERIF, Database::set_cursive_family),
        (Family::Fantasy, SANS_SERIF, Database::set_fantasy_family),
    ];
    for (family, names, set) in families {
        if has(fonts, family) {
            continue;
        }
        let name = names.iter().find(|name| has(fonts, Family::Name(name)));
        let name = name.map(|name| (*name).to_owned()).or_else(|| {
            let face = fonts.faces().next()?;
            Some(face.families.first()?.0.clone())
        });
        if let Some(name) = name {
            set(fonts, name);
        }
    }
}

fn has(fonts: &Database, family: Family) -> bool {
    let query = Query {
        families: &[family],
        ..Query::default()
    };
    fonts.query(&query).is_some()
}
