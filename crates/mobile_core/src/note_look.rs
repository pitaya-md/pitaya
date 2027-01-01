use std::{hash::Hash, sync::Arc};

use css::{Color, ColorScheme, FontFamilies, FontFamily, LineHeight};
use markdown::ListKind;
use note_style::{CheckboxLook, ItemMarker, LineStyle, Mark, NoteStyle};
use note_text::{CalloutKind, CodeLook, LineLook};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use settings::AppearanceSettings;
use theme::{FontFinder, FoundFont, LineLook as Stroke, Slant, TextStyle};
use theme_settings::theme_for;

use crate::themes::{parse, read_appearance};

/// What `normal` stands for, in multiples of the font size.
const NORMAL_LINE_HEIGHT: f32 = 1.2;

/// How notes look under a theme. Colors are `0xAARRGGBB`, and lengths are in pixels that do not
/// depend on the density of the screen.
#[derive(uniffi::Object)]
pub struct NoteLook {
    style: NoteStyle,
    text_styles: Mutex<Styles<TextKey, NoteTextStyle>>,
    line_styles: Mutex<Styles<LineKey, NoteLineStyle>>,
}

/// The manifest of a community theme with its stylesheet for the wanted variant.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CommunityTheme {
    pub manifest: String,
    pub stylesheet: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteTextStyle {
    /// From the most wanted one on. Names such as `monospace` and `system-ui` stand for a font of
    /// the system.
    pub families: Vec<String>,
    pub size: f32,
    /// From 1 to 1000, where 400 is normal.
    pub weight: f32,
    pub is_italic: bool,
    pub color: u32,
    pub background: Option<u32>,
    pub corner_radius: f32,
    /// How far the background goes beyond both ends of the text, without taking room.
    pub outset: f32,
    /// A line around the background.
    pub border: Option<u32>,
    /// How far the text stands above its row, or below it when negative.
    pub rise: f32,
    pub underline: Option<NoteStroke>,
    pub strikethrough: Option<NoteStroke>,
    pub is_link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteStroke {
    pub thickness: f32,
    pub color: u32,
    pub is_wavy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteLineStyle {
    /// Of each row of the line. Zero for a line that is not shown.
    pub row_height: f32,
    pub space_above: f32,
    pub space_below: f32,
    /// Where the first row starts.
    pub first_indent: f32,
    /// Where the rows after it start.
    pub indent: f32,
    pub trailing_indent: f32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotePage {
    pub background: u32,
    pub caret: u32,
    pub selection: u32,
    pub search_match: u32,
    pub selected_search_match: u32,
    pub max_text_width: f32,
    pub bullet: u32,
    pub bullet_size: f32,
    pub checkbox_size: f32,
    pub to_do: NoteCheckbox,
    pub done: NoteCheckbox,
    pub rule: u32,
    pub rule_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteCheckbox {
    pub fill: u32,
    pub border: u32,
    pub border_width: f32,
    pub radius: f32,
    /// The color of what is in the box.
    pub mark: u32,
}

/// What a line is, for its look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LineLayer {
    Heading(usize),
    Quote,
    Code {
        look: CodeLayer,
        place: usize,
    },
    Callout {
        known: Option<usize>,
        place: usize,
    },
    Item {
        is_numbered: bool,
        marker: ItemMarker,
        outer: Option<ItemMarker>,
        is_first: bool,
    },
    TableHeader,
    TableRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CodeLayer {
    Text,
    Fence,
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TextLayer {
    Mark { mark: Mark, heading_level: usize },
    CalloutTitle(Option<usize>),
}

/// The layers of a stretch of text, where later ones win.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct TextKey {
    pub lines: Vec<LineLayer>,
    pub marks: Vec<TextLayer>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct LineKey {
    pub layers: Vec<LineLayer>,
    pub is_hidden: bool,
}

/// Every style that a note needed, by number. Number 0 is that of plain text.
struct Styles<K, S> {
    numbers: FxHashMap<K, u32>,
    styles: Vec<S>,
}

impl<K: Default + Eq + Hash, S: PartialEq> Styles<K, S> {
    fn new(plain: S) -> Mutex<Self> {
        Mutex::new(Self {
            numbers: FxHashMap::from_iter([(K::default(), 0)]),
            styles: vec![plain],
        })
    }

    fn number(&mut self, key: K, style: impl FnOnce(&K) -> S) -> u32 {
        if let Some(number) = self.numbers.get(&key) {
            return *number;
        }
        let style = style(&key);
        let index = self.styles.iter().position(|other| *other == style);
        let index = index.unwrap_or_else(|| {
            self.styles.push(style);
            self.styles.len() - 1
        });
        self.numbers.insert(key, index as u32);
        index as u32
    }
}

#[uniffi::export]
impl NoteLook {
    /// `appearance` is that part of `app.json`. What cannot be read gives way to the standard look,
    /// because a note without a look would not show at all.
    #[uniffi::constructor]
    pub fn new(appearance: &str, community: Option<CommunityTheme>, is_dark: bool) -> Self {
        let appearance = read_appearance(appearance).unwrap_or_else(|error| {
            log::error!("a note shows without the appearance of the vault: {error}");
            AppearanceSettings::default()
        });
        let manifest = community.as_ref().and_then(|theme| {
            let manifest = parse(&theme.manifest);
            manifest
                .inspect_err(|error| log::error!("a note shows without its theme: {error}"))
                .ok()
        });
        let chosen = manifest.as_ref().zip(community.as_ref());
        let chosen = chosen.map(|(manifest, theme)| (manifest, &*theme.stylesheet));
        let scheme = match is_dark {
            true => ColorScheme::Dark,
            false => ColorScheme::Light,
        };
        let theme = theme_for(&appearance, chosen, scheme);
        let style = NoteStyle::new(&theme, &WantedFonts, false);
        Self {
            text_styles: Styles::new(text_style(&style, &TextKey::default())),
            line_styles: Styles::new(line_style(&style, &LineKey::default())),
            style,
        }
    }

    pub fn page(&self) -> NotePage {
        let NoteStyle { page, parts, .. } = &self.style;
        NotePage {
            background: argb(page.color),
            caret: argb(page.caret),
            selection: argb(page.selection),
            search_match: argb(page.search_match),
            selected_search_match: argb(page.selected_search_match),
            max_text_width: page.max_text_width,
            bullet: argb(parts.bullet),
            bullet_size: parts.bullet_size,
            checkbox_size: parts.checkbox_size,
            to_do: NoteCheckbox::from(&parts.to_do),
            done: NoteCheckbox::from(&parts.done),
            rule: argb(parts.rule),
            rule_width: parts.hairline,
        }
    }

    /// The text styles from number `first` on. New ones come as notes need them, and a number never
    /// changes its style.
    pub fn text_styles(&self, first: u32) -> Vec<NoteTextStyle> {
        let styles = &self.text_styles.lock().styles;
        styles.iter().skip(first as usize).cloned().collect()
    }

    /// The same for the styles of lines.
    pub fn line_styles(&self, first: u32) -> Vec<NoteLineStyle> {
        let styles = &self.line_styles.lock().styles;
        styles.iter().skip(first as usize).copied().collect()
    }
}

impl NoteLook {
    pub(crate) fn text_number(&self, key: TextKey) -> u32 {
        let mut styles = self.text_styles.lock();
        styles.number(key, |key| text_style(&self.style, key))
    }

    pub(crate) fn line_number(&self, key: LineKey) -> u32 {
        let mut styles = self.line_styles.lock();
        styles.number(key, |key| line_style(&self.style, key))
    }

    pub(crate) fn callout(&self, kind: &CalloutKind) -> Option<usize> {
        let named = |name: &str| {
            let mut callouts = self.style.callouts.iter();
            callouts.position(|(known, _)| **known == *name)
        };
        named(kind.name()).or_else(|| named(kind.known_as()))
    }

    pub(crate) fn line_layer(&self, look: &LineLook) -> LineLayer {
        let place = note_style::BoxLines::place;
        match look {
            LineLook::Heading(level) => LineLayer::Heading(*level),
            LineLook::Quote => LineLayer::Quote,
            LineLook::Code {
                look,
                is_first,
                is_last,
            } => LineLayer::Code {
                look: match look {
                    CodeLook::Text => CodeLayer::Text,
                    CodeLook::Fence => CodeLayer::Fence,
                    CodeLook::Added => CodeLayer::Added,
                    CodeLook::Removed => CodeLayer::Removed,
                },
                place: place(*is_first, *is_last),
            },
            LineLook::Callout {
                kind,
                is_first,
                is_last,
            } => LineLayer::Callout {
                known: self.callout(kind),
                place: place(*is_first, *is_last),
            },
            LineLook::Item {
                list,
                marker,
                outer,
                is_first,
            } => LineLayer::Item {
                is_numbered: *list != ListKind::Bullet,
                marker: *marker,
                outer: *outer,
                is_first: *is_first,
            },
            LineLook::TableHeader => LineLayer::TableHeader,
            LineLook::TableRow => LineLayer::TableRow,
        }
    }
}

/// Which fonts there are is for the system to say, so this keeps all that the theme asks for.
struct WantedFonts;

impl FontFinder for WantedFonts {
    fn find(&self, families: &FontFamilies) -> FoundFont {
        let mut names = families.iter().map(|family| match family {
            FontFamily::Named(name) => name.to_string(),
            FontFamily::Generic(family) => family.name().to_owned(),
        });
        FoundFont {
            family: names.next().unwrap_or_default().into(),
            fallbacks: Arc::new(names.collect()),
        }
    }
}

/// The box of a line, or `None` for a look that only changes its text.
fn line_box(style: &NoteStyle, layer: LineLayer) -> Option<&LineStyle> {
    let callout = |known: Option<usize>| match known {
        Some(known) => &style.callouts[known].1,
        None => &style.note,
    };
    Some(match layer {
        LineLayer::Heading(level) => &style.headings[level.clamp(1, 6) - 1],
        LineLayer::Quote => &style.quote,
        LineLayer::Code { look, place } => {
            let lines = match look {
                CodeLayer::Text => &style.code,
                CodeLayer::Fence => &style.fenced_code,
                CodeLayer::Added => &style.added_code,
                CodeLayer::Removed => &style.removed_code,
            };
            lines.line(place & 1 != 0, place & 2 != 0)
        }
        LineLayer::Callout { known, place } => {
            callout(known).lines.line(place & 1 != 0, place & 2 != 0)
        }
        LineLayer::Item {
            is_numbered,
            marker,
            outer,
            is_first,
        } => {
            let items = match is_numbered {
                true => &style.numbered_items,
                false => &style.bullet_items,
            };
            let item = items.get(marker, outer);
            if is_first { &item.first } else { &item.rest }
        }
        LineLayer::TableHeader | LineLayer::TableRow => return None,
    })
}

/// The look of the text that the layers of a line give it.
fn text_of_line(style: &NoteStyle, layers: &[LineLayer]) -> TextStyle {
    let mut text = style.page.text.clone();
    for layer in layers {
        text.refine(match layer {
            LineLayer::TableHeader => &style.table.header,
            LineLayer::TableRow => &style.table.cell,
            layer => match line_box(style, *layer) {
                Some(line) => &line.text,
                None => continue,
            },
        });
    }
    text
}

fn text_style(style: &NoteStyle, key: &TextKey) -> NoteTextStyle {
    let mut text = text_of_line(style, &key.lines).without_background();
    let mut over = note_style::MarkStyle::default();
    let mut is_link = false;
    for layer in &key.marks {
        match layer {
            TextLayer::Mark {
                mark,
                heading_level,
            } => {
                let mark = &style.marks[(*heading_level).min(6)][*mark as usize];
                text.refine(&mark.text);
                is_link |= mark.is_link;
                over.rise += mark.rise;
                if mark.text.background_color.is_some() {
                    over.corner_radius = mark.corner_radius;
                    over.outset = mark.outset;
                    over.border = mark.border;
                }
            }
            TextLayer::CalloutTitle(known) => {
                let callout = known.map_or(&style.note, |known| &style.callouts[known].1);
                text.refine(&callout.title);
            }
        }
    }
    let color = text.color.unwrap_or(Color::BLACK);
    let stroke = |stroke: Option<Stroke>| {
        let stroke = stroke.filter(|stroke| stroke.thickness > 0.)?;
        Some(NoteStroke {
            thickness: stroke.thickness,
            color: argb(stroke.color.unwrap_or(color)),
            is_wavy: stroke.is_wavy,
        })
    };
    let families = text.family.iter().map(|family| family.to_string());
    let fallbacks = text
        .fallbacks
        .iter()
        .flat_map(|names| names.iter().cloned());
    NoteTextStyle {
        families: families.chain(fallbacks).collect(),
        size: text.size.unwrap_or(style.page.font_size),
        weight: text.weight.unwrap_or(400.),
        is_italic: text.slant.is_some_and(|slant| slant != Slant::Upright),
        color: argb(color),
        background: text.background_color.map(argb),
        corner_radius: over.corner_radius,
        outset: over.outset,
        border: over.border.map(argb),
        rise: over.rise,
        underline: stroke(text.underline),
        strikethrough: stroke(text.strikethrough),
        is_link,
    }
}

fn line_style(style: &NoteStyle, key: &LineKey) -> NoteLineStyle {
    let mut line = NoteLineStyle {
        row_height: 0.,
        space_above: 0.,
        space_below: 0.,
        first_indent: 0.,
        indent: 0.,
        trailing_indent: 0.,
    };
    if key.is_hidden {
        return line;
    }
    let text = text_of_line(style, &key.layers);
    let size = text.size.unwrap_or(style.page.font_size);
    line.row_height = match text.line_height {
        Some(LineHeight::Px(height)) => height,
        Some(LineHeight::Number(times)) => size * times,
        Some(LineHeight::Normal) | None => size * NORMAL_LINE_HEIGHT,
    };
    let boxes = key.layers.iter().map(|layer| line_box(style, *layer));
    let mut hanging = 0.;
    for own in boxes.flatten() {
        line.space_above += own.padding.top;
        line.space_below += own.padding.bottom;
        line.first_indent += own.padding.left;
        line.trailing_indent += own.padding.right;
        hanging += own.hanging_indent;
    }
    line.indent = line.first_indent + hanging;
    line
}

impl From<&CheckboxLook> for NoteCheckbox {
    fn from(look: &CheckboxLook) -> Self {
        Self {
            fill: argb(look.fill),
            border: argb(look.border),
            border_width: look.border_width,
            radius: look.radius,
            mark: argb(look.mark),
        }
    }
}

fn argb(color: Color) -> u32 {
    let [red, green, blue, alpha] = color.to_rgba8();
    u32::from_be_bytes([alpha, red, green, blue])
}
