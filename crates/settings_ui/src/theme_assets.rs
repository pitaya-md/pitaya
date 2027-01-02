use language::tr;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    num::NonZero,
    panic::resume_unwind,
    path::Path,
    sync::Arc,
    thread::{self, ScopedJoinHandle},
};

use css::ColorScheme;
use font_files::{FontError, FontFile, MOST_BYTES, MOST_BYTES_OF_THEME, MOST_FILES, Naming};
use icon_files::{IconError, IconFile};
use picture_files::{PictureError, PictureFile};
use theme::{ThemeFile, ThemeFiles, ThemeFont};
use ui::{THEME_FONT, ThemeAssets, ThemeFontFamily};
use vault::Vault;
use xxhash_rust::xxh3::Xxh3;

use crate::InstalledTheme;

const NORMAL: f32 = 400.;
const BOLD: f32 = 700.;
/// Those that are taken out of a font that holds many. Text is seldom drawn with others.
const WEIGHTS: [f32; 5] = [300., NORMAL, 500., 600., BOLD];

/// What one theme brings besides its stylesheets, for each of its variants.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LoadedAssets {
    pub theme: Arc<str>,
    light: Arc<ThemeAssets>,
    dark: Arc<ThemeAssets>,
}

#[derive(Debug, thiserror::Error)]
enum Problem {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Font(#[from] FontError),
    #[error(transparent)]
    Icon(#[from] IconError),
    #[error(transparent)]
    Picture(#[from] PictureError),
    #[error("{}", tr!("the file is too large"))]
    TooLarge,
    #[error("{}", tr!("the file is outside the theme"))]
    Outside,
    #[error("{}", tr!("the theme brings too many files of this kind"))]
    TooMany,
}

impl LoadedAssets {
    /// The files of the theme with this name, if it is among `themes`. Blocks. Those that cannot be
    /// used are left out.
    pub fn load(name: Arc<str>, themes: &[InstalledTheme], vault: &Vault) -> Self {
        let Some(theme) = themes.iter().find(|theme| theme.manifest.name == name) else {
            return Self {
                theme: name,
                ..Self::default()
            };
        };
        let folder = vault.location().join(theme.folder.as_str());
        let named = |scheme| ThemeFiles::named_by(&theme.manifest, scheme, theme.source(scheme));
        let (light, dark) = (named(ColorScheme::Light), named(ColorScheme::Dark));
        let mut files = Files {
            folder: &folder,
            fonts: HashMap::new(),
            size: 0,
            made: 0,
            icons: HashMap::new(),
            pictures: HashMap::new(),
            size_of_pictures: 0,
        };
        let of_light = Arc::new(files.assets(&light));
        Self {
            theme: name,
            dark: match light == dark {
                true => Arc::clone(&of_light),
                false => Arc::new(files.assets(&dark)),
            },
            light: of_light,
        }
    }

    pub fn get(&self, is_dark: bool) -> &Arc<ThemeAssets> {
        match is_dark {
            true => &self.dark,
            false => &self.light,
        }
    }
}

struct Files<'a> {
    folder: &'a Path,
    fonts: HashMap<ThemeFile, Option<FontFile>>,
    /// How large the fonts are that are read so far, and what was made of them.
    size: usize,
    made: usize,
    icons: HashMap<ThemeFile, Option<IconFile>>,
    pictures: HashMap<ThemeFile, Option<PictureFile>>,
    size_of_pictures: usize,
}

impl Files<'_> {
    fn assets(&mut self, named: &ThemeFiles) -> ThemeAssets {
        ThemeAssets {
            fonts: self.families(&named.fonts),
            icons: named
                .icons
                .iter()
                .filter_map(|file| Some((file.clone(), Arc::clone(self.icon(file)?.bytes()))))
                .collect(),
            pictures: named
                .pictures
                .iter()
                .filter_map(|file| Some((file.clone(), self.picture(file)?.clone())))
                .collect(),
        }
    }

    fn icon(&mut self, file: &ThemeFile) -> Option<&IconFile> {
        if !self.icons.contains_key(file) {
            let icon = match self.icons.len() < icon_files::MOST_FILES {
                true => self
                    .bytes(file, icon_files::MOST_BYTES)
                    .and_then(|bytes| Ok(IconFile::read(&bytes)?)),
                false => Err(Problem::TooMany),
            };
            let icon = self.or_warn(file, icon);
            self.icons.insert(file.clone(), icon);
        }
        self.icons.get(file)?.as_ref()
    }

    fn picture(&mut self, file: &ThemeFile) -> Option<&PictureFile> {
        if !self.pictures.contains_key(file) {
            let picture = self.read_picture(file);
            let picture = self.or_warn(file, picture);
            self.pictures.insert(file.clone(), picture);
        }
        self.pictures.get(file)?.as_ref()
    }

    fn read_picture(&mut self, file: &ThemeFile) -> Result<PictureFile, Problem> {
        if self.pictures.len() >= picture_files::MOST_FILES {
            return Err(Problem::TooMany);
        }
        let left = picture_files::MOST_BYTES_OF_THEME - self.size_of_pictures;
        let bytes = self.bytes(file, picture_files::MOST_BYTES.min(left))?;
        self.size_of_pictures += bytes.len();
        Ok(PictureFile::read(bytes)?)
    }

    fn families(&mut self, fonts: &[ThemeFont]) -> Vec<ThemeFontFamily> {
        let mut families: Vec<(String, Vec<&ThemeFont>)> = Vec::new();
        for font in fonts {
            let name = font.family.to_lowercase();
            let index = families.iter().position(|(known, _)| *known == name);
            let index = index.unwrap_or_else(|| {
                families.push((name, Vec::new()));
                families.len() - 1
            });
            let faces = &mut families[index].1;
            // The last one wins. Fonts often come in parts, one for each script, and those without
            // the basic letters cannot be read here.
            if self.font(&font.file).is_some() {
                faces.retain(|face| face.weight != font.weight || face.is_italic != font.is_italic);
                faces.push(font);
            }
        }
        let families = families.into_iter().filter_map(|(name, faces)| {
            let files = faces
                .into_iter()
                .filter_map(|face| Some((face, self.fonts.get(&face.file)?.as_ref()?)));
            let family = family(name, &files.collect::<Vec<_>>())?;
            // Fonts are kept in a form that can grow without end when it is written out.
            self.made += family.files.iter().map(Vec::len).sum::<usize>();
            let has_room = self.made <= MOST_BYTES_OF_THEME;
            if !has_room {
                log::warn!("{}: {}", family.name, FontError::TooLarge);
            }
            has_room.then_some(family)
        });
        families.collect()
    }

    fn font(&mut self, file: &ThemeFile) -> Option<&FontFile> {
        if !self.fonts.contains_key(file) {
            let font = self.read_font(file);
            let font = self.or_warn(file, font);
            self.fonts.insert(file.clone(), font);
        }
        self.fonts.get(file)?.as_ref()
    }

    fn read_font(&mut self, file: &ThemeFile) -> Result<FontFile, Problem> {
        if self.fonts.len() >= MOST_FILES {
            return Err(Problem::TooMany);
        }
        let most = MOST_BYTES.min(MOST_BYTES_OF_THEME - self.size);
        let bytes = self.bytes(file, most)?;
        self.size += bytes.len();
        Ok(FontFile::read(bytes)?)
    }

    fn or_warn<T>(&self, file: &ThemeFile, read: Result<T, Problem>) -> Option<T> {
        let folder = self.folder.display();
        read.inspect_err(|problem| log::warn!("{folder}: {}: {problem}", file.as_str()))
            .ok()
    }

    fn bytes(&self, file: &ThemeFile, most: usize) -> Result<Vec<u8>, Problem> {
        // This follows links, so what one leads to is seen for what it is.
        let location = self.folder.join(file.as_str()).canonicalize()?;
        if !location.starts_with(self.folder.canonicalize()?) || !location.is_file() {
            return Err(Problem::Outside);
        }
        let mut bytes = Vec::new();
        File::open(location)?
            .take(most as u64 + 1)
            .read_to_end(&mut bytes)?;
        match bytes.len() <= most {
            true => Ok(bytes),
            false => Err(Problem::TooLarge),
        }
    }
}

/// The answers are in the order of `items`.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let share = items.len().div_ceil(threads).max(1);
    thread::scope(|scope| {
        let work = &work;
        let shares = items.chunks(share);
        let shares = shares.map(|share| scope.spawn(move || share.iter().map(work).collect()));
        let shares: Vec<ScopedJoinHandle<'_, Vec<R>>> = shares.collect();
        let shares = shares.into_iter();
        let done = shares.map(|share| share.join().unwrap_or_else(|panic| resume_unwind(panic)));
        done.flatten().collect()
    })
}

/// Names the files after what is in them, so that the same family is the same font every time.
fn family(name: String, faces: &[(&ThemeFont, &FontFile)]) -> Option<ThemeFontFamily> {
    let mut hash = Xxh3::new();
    hash.update(name.as_bytes());
    for (face, file) in faces {
        hash.update(&face.weight.start().to_be_bytes());
        hash.update(&face.weight.end().to_be_bytes());
        hash.update(&[u8::from(face.is_italic)]);
        hash.update(file.bytes());
    }
    let mark = format!("{:032x}", hash.digest128());
    let known_as = format!("{THEME_FONT}{mark}");
    let single = |face: &ThemeFont| {
        (face.weight.start() == face.weight.end()).then_some(*face.weight.start())
    };
    let has_bold = |is_italic| {
        let mut faces = faces.iter().filter(|(face, _)| face.is_italic == is_italic);
        faces.any(|(face, _)| *face.weight.end() >= BOLD)
    };
    let mut wanted = Vec::new();
    for (face, file) in faces {
        let Some(range) = file.weights() else {
            wanted.push((*file, single(face), None, face.is_italic));
            continue;
        };
        let mut weights = match single(face) {
            Some(weight) if weight == NORMAL && !has_bold(face.is_italic) => vec![NORMAL, BOLD],
            Some(weight) => vec![weight],
            None => WEIGHTS
                .into_iter()
                .filter(|weight| face.weight.contains(weight) && range.contains(weight))
                .collect(),
        };
        if weights.is_empty() {
            weights.push(*face.weight.end());
        }
        wanted.extend(weights.into_iter().map(|weight| {
            let drawn = weight.clamp(*range.start(), *range.end());
            (*file, Some(weight), Some(drawn), face.is_italic)
        }));
    }
    let fonts = in_parallel(&wanted, |(file, weight, drawn, is_italic)| {
        let font = drawn.map_or_else(|| Ok((*file).clone()), |drawn| file.at_weight(drawn));
        let font = font.inspect_err(|error| log::warn!("the font {name}: {error}"));
        Some((font.ok()?, *weight, *is_italic))
    });
    let mut fonts: Vec<(FontFile, Option<f32>, bool)> = fonts.into_iter().flatten().collect();
    if fonts.iter().all(|(_, _, is_italic)| !is_italic) {
        // Words that someone stresses must not look like the others.
        let slanted = fonts
            .iter()
            .filter(|(_, weight, _)| weight.is_none_or(|weight| [NORMAL, BOLD].contains(&weight)))
            .filter_map(|(font, weight, _)| Some((font.slanted()?.ok()?, *weight, true)));
        let slanted: Vec<_> = slanted.collect();
        fonts.extend(slanted);
    }
    let files = fonts.into_iter().enumerate();
    let files = files.filter_map(|(index, (font, weight, is_italic))| {
        let naming = Naming {
            family: &known_as,
            unique: &format!("PitayaTheme-{mark}-{index}"),
            weight: weight.map(|weight| weight as u16),
            is_italic,
        };
        let renamed = font.renamed(&naming);
        let renamed = renamed.inspect_err(|error| log::warn!("the font {name}: {error}"));
        Some(renamed.ok()?.into_bytes())
    });
    let files: Vec<_> = files.collect();
    (!files.is_empty()).then(|| ThemeFontFamily {
        known_as: known_as.into(),
        files,
        name,
    })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const BOXES: &[u8] = include_bytes!("../../font_files/tests/boxes.woff2");

    #[test]
    fn a_theme_has_only_the_fonts_in_its_folder() {
        let folder = TempDir::new().unwrap();
        let boxes = FontFile::unpack(BOXES.to_vec()).unwrap();
        let light = boxes.at_weight(300.).unwrap();
        std::fs::write(folder.path().join("secret.ttf"), boxes.bytes()).unwrap();
        for (name, font) in [("one", &boxes), ("two", &light)] {
            let theme = folder.path().join(".pitaya/themes").join(name);
            std::fs::create_dir_all(theme.join("fonts")).unwrap();
            let manifest = format!(
                r#"{{"id": "{name}", "name": "{name}", "displayName": "{name}", "author": "A",
                    "version": "1.0.0", "colorschemes": {{"dark": "a.css", "light": "a.css"}}}}"#
            );
            std::fs::write(theme.join("pitaya.json"), manifest).unwrap();
            let css = "@font-face { font-family: Boxes; src: url(fonts/boxes.ttf) }
                @font-face { font-family: Secret; src: url(fonts/secret.ttf) }
                @font-face { font-family: Damaged; src: url(a.ttf) }
                body { --list-bullet-icon: url(icons/leaf.svg); --callout-note-icon: url(a.svg) }
                .app-main { background-image: url(icons/leaf.svg) }
                .app-sidebar { background-image: url(a.svg) }";
            std::fs::write(theme.join("a.css"), css).unwrap();
            std::fs::write(theme.join("a.ttf"), css).unwrap();
            std::fs::write(theme.join("a.svg"), css).unwrap();
            std::fs::create_dir(theme.join("icons")).unwrap();
            let leaf = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h9v9z"/></svg>"#;
            std::fs::write(theme.join("icons/leaf.svg"), leaf).unwrap();
            std::fs::write(theme.join("fonts/boxes.ttf"), font.bytes()).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(
                folder.path().join("secret.ttf"),
                theme.join("fonts/secret.ttf"),
            )
            .unwrap();
        }
        let (vault, _events) = Vault::open(folder.path()).unwrap();
        let themes = InstalledTheme::load_all(&vault);
        let fonts = |name: &str| {
            let loaded = LoadedAssets::load(name.into(), &themes, &vault);
            Arc::clone(loaded.get(true))
        };
        let (one, two) = (fonts("one"), fonts("two"));
        let known_as = |fonts: &ThemeAssets| {
            let [family] = &fonts.fonts[..] else {
                panic!("the damaged font and the one outside are left out");
            };
            assert_eq!(family.name, "boxes");
            assert!(family.known_as.starts_with(THEME_FONT));
            family.known_as.clone()
        };
        assert_ne!(known_as(&one), known_as(&two));
        assert_eq!(known_as(&one), known_as(&fonts("one")));
        assert_eq!(*fonts("gone"), ThemeAssets::default());

        let icons: Vec<_> = one.icons.keys().map(ThemeFile::as_str).collect();
        assert_eq!(icons, ["icons/leaf.svg"]);
        let pictures: Vec<_> = one.pictures.keys().map(ThemeFile::as_str).collect();
        assert_eq!(pictures, ["icons/leaf.svg"]);

        // The first font has many weights: a normal and a bold one, and each of them leaning.
        assert_eq!(one.fonts[0].files.len(), 4);
        for file in &one.fonts[0].files {
            FontFile::read(file.clone()).unwrap();
        }
    }
}
