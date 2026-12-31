//! The pictures that a theme puts behind parts of the window. Text comes over them, so each is
//! covered by the color that would be there without it, as much as reading asks for.

use std::{
    collections::{HashMap, HashSet},
    mem,
    sync::Arc,
};

use gpui::{
    App, Global, Hsla, Image, ImageFormat, IntoElement, ObjectFit, ParentElement, RenderImage,
    Styled, StyledImage, SvgRenderer, Task, div, img,
};
use picture_files::{PictureFile, PictureKind};
use theme::{Hook, PictureFit, Theme, ThemeFile};

use crate::active_theme::{ActiveTheme, ThemeContext};
use crate::control::over;
use crate::hook_style::{LEAST_CONTRAST, hsla};
use crate::visible::{LEAST_DIFFERENCE, LEAST_RING_CONTRAST, css_color, difference};

/// What WCAG 2 asks for text of the usual size.
const LEAST_TEXT_CONTRAST: f32 = 4.5;
/// Those of a drawing, which has no pixels of its own.
const DRAWN_PIXELS: f32 = 8_000_000.;
const LONGEST_DRAWN: f32 = 4_096.;
/// GPUI draws twice as many pixels to each side as a drawing asks for.
const SMOOTHING: f32 = 2.;
/// How many parts of a picture are looked at, to each side.
const PARTS: usize = 96;
/// Shades of each channel that count as different, which are fewer than there are parts.
const SHADES: f32 = 32.;
const STEPS: u8 = 20;
/// How much is left of what the theme shows worse than it should without a picture. It would otherwise
/// ask for no picture at all.
const KEPT: f32 = 0.8;

#[derive(Default)]
struct Pictures {
    files: HashMap<ThemeFile, PictureFile>,
    decoded: Vec<(PictureFile, Decoded)>,
    decoding: Vec<(PictureFile, Task<()>)>,
    shown: Vec<Shown>,
    covering: Option<Task<()>>,
}

impl Global for Pictures {}

#[derive(Clone)]
struct Decoded {
    image: Arc<RenderImage>,
    /// The colors that are in it, each once.
    colors: Arc<[Hsla]>,
}

struct Shown {
    hook: Hook,
    image: Arc<RenderImage>,
    fit: PictureFit,
    over: Over,
    cover: Hsla,
}

/// A picture in its place, before it is known how much covers it.
struct Placed {
    hook: Hook,
    decoded: Decoded,
    fit: PictureFit,
    over: Over,
    /// From the last time, when nothing that it depends on changed.
    cover: Option<Hsla>,
}

impl Placed {
    fn covered(self) -> Shown {
        let cover = self.cover;
        Shown {
            cover: cover.unwrap_or_else(|| self.over.cover(&self.decoded.colors)),
            hook: self.hook,
            image: self.decoded.image,
            fit: self.fit,
            over: self.over,
        }
    }
}

/// Whether the theme in use has a picture for the hook, which may still be on its way.
pub fn has_picture(hook: Hook, cx: &App) -> bool {
    file_of(hook, cx.theme().source(), cx).is_some()
}

/// Whether notes in the theme can have a picture behind them. What they draw fainter than text is then lost.
pub fn has_picture_behind_notes(theme: &Theme, cx: &App) -> bool {
    let places = [Hook::AppShell, Hook::AppMain, Hook::MarkdownSurface];
    places
        .into_iter()
        .any(|hook| file_of(hook, theme, cx).is_some())
}

/// What to put first in the element of the hook, which has to be positioned.
pub fn theme_picture(hook: Hook, cx: &App) -> Option<impl IntoElement + use<>> {
    let mut shown = cx.try_global::<Pictures>()?.shown.iter();
    let shown = shown.find(|shown| shown.hook == hook)?;
    let fit = match shown.fit {
        PictureFit::Cover => ObjectFit::Cover,
        PictureFit::Contain => ObjectFit::Contain,
        PictureFit::Stretch => ObjectFit::Fill,
    };
    let picture = img(shown.image.clone()).size_full().object_fit(fit);
    let cover = div().absolute().inset_0().bg(shown.cover);
    let place = div().absolute().inset_0().overflow_hidden();
    Some(place.child(picture).child(cover))
}

/// Takes the files that the next theme can name.
pub(crate) fn use_pictures(files: &HashMap<ThemeFile, PictureFile>, cx: &mut App) {
    if files.is_empty() && !cx.has_global::<Pictures>() {
        return;
    }
    cx.default_global::<Pictures>().files.clone_from(files);
}

/// Decodes the pictures that the theme in use shows, and lets go of the others.
pub(crate) fn follow_theme(cx: &mut App) {
    if !cx.has_global::<Pictures>() {
        return;
    }
    let used: Vec<PictureFile> = Hook::ALL
        .iter()
        .filter_map(|hook| file_of(*hook, cx.theme().source(), cx).cloned())
        .collect();
    let pictures = cx.global_mut::<Pictures>();
    pictures.decoding.retain(|(file, _)| used.contains(file));
    let decoded = mem::take(&mut pictures.decoded);
    let (kept, dropped) = decoded
        .into_iter()
        .partition(|(file, _)| used.contains(file));
    pictures.decoded = kept;
    for file in used {
        let pictures = cx.global::<Pictures>();
        let is_decoded = pictures.decoded.iter().any(|(known, _)| *known == file);
        let is_decoding = pictures.decoding.iter().any(|(known, _)| *known == file);
        if !is_decoded && !is_decoding {
            let task = decode_later(file.clone(), cx);
            let pictures = cx.global_mut::<Pictures>();
            pictures.decoding.push((file, task));
        }
    }
    arrange(cx);
    for (_, Decoded { image, .. }) in dropped {
        cx.drop_image(image, None);
    }
}

fn file_of<'a>(hook: Hook, theme: &Theme, cx: &'a App) -> Option<&'a PictureFile> {
    let picture = theme.picture(hook)?;
    cx.try_global::<Pictures>()?.files.get(&picture.file)
}

fn decode_later(file: PictureFile, cx: &App) -> Task<()> {
    let renderer = cx.svg_renderer();
    let source = file.clone();
    let decoding = cx
        .background_executor()
        .spawn(async move { decode(&source, renderer) });
    cx.spawn(async move |cx| {
        let decoded = decoding.await;
        cx.update(|cx| {
            if let Some(decoded) = decoded {
                cx.global_mut::<Pictures>().decoded.push((file, decoded));
                arrange(cx);
            }
        });
    })
}

fn decode(file: &PictureFile, renderer: SvgRenderer) -> Option<Decoded> {
    let raster = |format| {
        let image = Image::from_bytes(format, file.bytes().to_vec());
        image.to_image_data(renderer.clone())
    };
    let image = match file.kind() {
        PictureKind::Png => raster(ImageFormat::Png),
        PictureKind::Jpeg => raster(ImageFormat::Jpeg),
        PictureKind::WebP => raster(ImageFormat::Webp),
        PictureKind::Drawing { width, height } => {
            let scale = (DRAWN_PIXELS / (width * height)).sqrt();
            let scale = scale.min(LONGEST_DRAWN / width.max(height));
            let drawn = renderer.render_single_frame(file.bytes(), scale / SMOOTHING);
            drawn.map_err(Into::into)
        }
    };
    let image = image.inspect_err(|error| log::warn!("a picture of the theme: {error}"));
    let image = image.ok()?;
    Some(Decoded {
        colors: colors_of(&image)?,
        image,
    })
}

/// The middle color of each part of the picture.
fn colors_of(image: &RenderImage) -> Option<Arc<[Hsla]>> {
    let size = image.size(0);
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let mut parts = vec![[0_u64; 5]; PARTS * PARTS];
    for (row, line) in image.as_bytes(0)?.chunks_exact(width * 4).enumerate() {
        for (column, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            let part = &mut parts[row * PARTS / height * PARTS + column * PARTS / width];
            let alpha = u64::from(pixel[3]);
            for (sum, channel) in part.iter_mut().zip(&pixel[..3]) {
                *sum += u64::from(*channel) * alpha;
            }
            part[3] += alpha;
            part[4] += 1;
        }
    }
    let colors = parts.into_iter().filter(|part| part[4] > 0);
    let colors = colors.map(|[blue, green, red, alpha, count]| {
        let share = |sum: u64, all: u64| sum as f32 / (all.max(1) * 255) as f32;
        [
            share(red, alpha),
            share(green, alpha),
            share(blue, alpha),
            share(alpha, count),
        ]
        .map(|channel| (channel * SHADES).round() as u8)
    });
    let colors: HashSet<[u8; 4]> = colors.collect();
    let colors = colors.into_iter().map(|color| {
        let [r, g, b, a] = color.map(|channel| f32::from(channel) / SHADES);
        gpui::Rgba { r, g, b, a }.into()
    });
    Some(colors.collect())
}

/// Shows the pictures as soon as it is known how much covers them. Until then a picture stays as it was
/// if the color of its place did, and is away otherwise, because the text over it changed too.
fn arrange(cx: &mut App) {
    let theme = cx.theme();
    let pictures = cx.global::<Pictures>();
    let placed = Hook::ALL.iter().filter_map(|hook| {
        let picture = theme.source().picture(*hook)?;
        let file = pictures.files.get(&picture.file)?;
        let mut decoded = pictures.decoded.iter();
        let (_, decoded) = decoded.find(|(known, _)| known == file)?;
        let over = Over::new(*hook, theme);
        let mut shown = pictures.shown.iter();
        let shown =
            shown.find(|shown| Arc::ptr_eq(&shown.image, &decoded.image) && shown.over == over);
        Some(Placed {
            hook: *hook,
            decoded: decoded.clone(),
            fit: picture.fit,
            over,
            cover: shown.map(|shown| shown.cover),
        })
    });
    let placed: Vec<_> = placed.collect();
    if placed.iter().all(|placed| placed.cover.is_some()) {
        let pictures = cx.global_mut::<Pictures>();
        pictures.shown = placed.into_iter().map(Placed::covered).collect();
        pictures.covering = None;
        return;
    }
    let stays = |shown: &Shown| {
        placed.iter().any(|placed| {
            placed.hook == shown.hook
                && Arc::ptr_eq(&placed.decoded.image, &shown.image)
                && placed.over.ground == shown.over.ground
        })
    };
    cx.global_mut::<Pictures>().shown.retain(stays);
    let covering = cx
        .background_executor()
        .spawn(async move { placed.into_iter().map(Placed::covered).collect() });
    let covering = cx.spawn(async move |cx| {
        let shown = covering.await;
        cx.update(|cx| {
            cx.global_mut::<Pictures>().shown = shown;
            cx.refresh_windows();
        });
    });
    cx.global_mut::<Pictures>().covering = Some(covering);
}

/// What has to be seen over a picture.
#[derive(PartialEq)]
struct Over {
    /// The color of the place without a picture.
    ground: Hsla,
    /// Each with the contrast that it needs.
    inks: Vec<(Hsla, f32)>,
    /// Behind the selected row.
    selected: Hsla,
}

impl Over {
    fn new(hook: Hook, theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let own = |hook: Hook| theme.hook(hook)?.background_color();
        let page =
            own(Hook::AppShell).map_or(colors.background, |own| over(colors.background, own));
        let inside: &[Hook] = match hook {
            Hook::AppSidebar => &[Hook::AppSidebar, Hook::FileTreeItem, Hook::FileTreeFolder],
            Hook::AppShell if own(Hook::AppSidebar).is_none() => &[
                Hook::AppShell,
                Hook::AppSidebar,
                Hook::AppMain,
                Hook::MarkdownSurface,
                Hook::ReadingViewContent,
            ],
            _ => &[
                Hook::AppMain,
                Hook::MarkdownSurface,
                Hook::ReadingViewContent,
            ],
        };
        let text = inside
            .iter()
            .filter_map(|hook| theme.hook(*hook)?.rest.text.color);
        let text = text.chain([colors.text]);
        let mut inks: Vec<_> = text.map(|color| (color, LEAST_TEXT_CONTRAST)).collect();
        inks.push((colors.text_muted, LEAST_CONTRAST));
        inks.push((colors.accent_text, LEAST_CONTRAST));
        inks.push((colors.border_focus, LEAST_RING_CONTRAST));
        if hook != Hook::AppSidebar {
            // Notes have the colors of the theme as they are.
            let notes = &theme.source().tokens.semantic;
            inks.push((hsla(notes.text.primary), LEAST_TEXT_CONTRAST));
            inks.push((hsla(notes.text.muted), LEAST_CONTRAST));
        }
        let ground = match hook {
            Hook::AppShell => page,
            Hook::AppSidebar => over(page, own(hook).unwrap_or(colors.sidebar)),
            hook => own(hook).map_or(page, |own| over(page, own)),
        };
        Self {
            ground,
            inks,
            selected: own(Hook::ActiveFileTreeItem).unwrap_or(colors.fill_selected),
        }
    }

    /// The color of the place, only as solid as it has to be.
    fn cover(&self, colors: &[Hsla]) -> Hsla {
        let behind =
            |color: Hsla, share: f32| over(over(self.ground, color), self.ground.opacity(share));
        let contrast =
            |ink: Hsla, ground: Hsla| css_color(over(ground, ink)).contrast(css_color(ground));
        let needs = self.inks.iter().map(|(ink, least)| {
            let without = contrast(*ink, self.ground);
            (*ink, least.min(without * KEPT))
        });
        let needs: Vec<_> = needs.collect();
        let stands_out = |ground: Hsla| difference(over(ground, self.selected), ground);
        let least_apart = (stands_out(self.ground) * KEPT).min(LEAST_DIFFERENCE);
        let is_enough = |color: Hsla, share: f32| {
            let ground = behind(color, share);
            let mut needs = needs.iter();
            needs.all(|(ink, least)| contrast(*ink, ground) >= *least)
                && stands_out(ground) >= least_apart
        };
        let share = |step: u8| f32::from(step) / f32::from(STEPS);
        let mut step = 0;
        let mut enough_for = 0;
        // More of the ground can also be worse for a color between it and the text, so the step has to
        // be enough for all of them in a row.
        for color in colors.iter().cycle() {
            if enough_for == colors.len() || step == STEPS {
                break;
            }
            while step < STEPS && !is_enough(*color, share(step)) {
                step += 1;
                enough_for = 0;
            }
            enough_for += 1;
        }
        self.ground.opacity(share(step))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_covered_as_much_as_reading_asks_for() {
        let over = Over {
            ground: gpui::white(),
            inks: vec![(gpui::black(), LEAST_TEXT_CONTRAST)],
            selected: gpui::black().opacity(0.08),
        };
        let share = |light: f32| over.cover(&[gpui::hsla(0., 0., light, 1.)]).a;
        assert_eq!(share(0.9), 0.);
        assert!((0.4..0.6).contains(&share(0.)), "{}", share(0.));
        assert!(share(0.2) < share(0.));

        let faint = Over {
            inks: vec![(gpui::hsla(0., 0., 0.8, 1.), LEAST_TEXT_CONTRAST)],
            selected: gpui::white().opacity(0.5),
            ..over
        };
        assert_eq!(faint.cover(&[gpui::hsla(0., 0., 0.3, 1.)]).a, 0.);
    }
}
