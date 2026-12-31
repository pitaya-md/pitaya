use std::{borrow::Cow, sync::Arc};

use gpui::{
    AbsoluteLength, App, AssetSource, Hsla, IntoElement, ParentElement, Rems, RenderOnce, Result,
    SharedString, Styled, Svg, TextRun, Window, div, font, prelude::FluentBuilder, relative, svg,
};
pub use icons::IconName;
use theme::IconPlace;

use crate::{EMOJI_FONT, ThemeContext, rems_from_px, theme_icon};

/// The files of this crate's components. Give them to the application with
/// [`with_assets`](gpui::Application::with_assets), or from its own [`AssetSource`].
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(icons::file(path).map(|icon| Cow::Borrowed(icon.as_bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let paths = IconName::ALL.iter().map(|icon| icon.path());
        Ok(paths
            .filter(|icon| icon.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// What an icon looks like. It is drawn in a single color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconShape {
    Named(IconName),
    /// An SVG that a theme brings.
    Own(Arc<[u8]>),
}

impl IconShape {
    pub fn draw(&self, size: impl Into<AbsoluteLength>, color: Hsla) -> Svg {
        let icon = match self {
            Self::Named(icon) => svg().path(icon.path()),
            Self::Own(icon) => svg().data(icon),
        };
        icon.size(size.into()).flex_none().text_color(color)
    }
}

/// The sizes of icons next to text of 13 pixels. The drawings look as large as those of Obsidian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconSize {
    /// The arrow that opens a folder or a group.
    Disclosure,
    /// In a line of small text, such as a date or a tag.
    XSmall,
    /// Almost everywhere: rows, buttons, menus and tabs.
    Small,
    Large,
}

impl IconSize {
    pub const fn rems(self) -> Rems {
        rems_from_px(match self {
            Self::Disclosure => 17.0,
            Self::XSmall => 16.0,
            Self::Small => 18.0,
            Self::Large => 21.0,
        })
    }
}

impl From<IconSize> for AbsoluteLength {
    fn from(size: IconSize) -> Self {
        size.rems().into()
    }
}

#[derive(Clone, Debug)]
enum Face {
    Named(IconName),
    Emoji(SharedString),
}

/// How large the font of an emoji is next to an icon, so that both look equally large.
const EMOJI_SCALE: f32 = 0.85;

/// An icon in the color of the text around it, or an emoji in its place. It says nothing to
/// assistive technology, so what holds it needs a label.
#[derive(Clone, Debug, IntoElement)]
pub struct Icon {
    face: Face,
    size: AbsoluteLength,
    color: Option<Hsla>,
    place: Option<IconPlace>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self::with_face(Face::Named(name))
    }

    /// An emoji, which has its own colors.
    pub fn emoji(emoji: impl Into<SharedString>) -> Self {
        Self::with_face(Face::Emoji(emoji.into()))
    }

    pub(crate) fn is_emoji(&self) -> bool {
        matches!(self.face, Face::Emoji(_))
    }

    fn with_face(face: Face) -> Self {
        Self {
            face,
            size: IconSize::Small.into(),
            color: None,
            place: None,
        }
    }

    /// Where the icon is, when a theme can have one of its own there.
    pub fn place(mut self, place: IconPlace) -> Self {
        self.place = Some(place);
        self
    }

    pub fn size(mut self, size: impl Into<AbsoluteLength>) -> Self {
        self.size = size.into();
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        Self::new(name)
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let name = match self.face {
            Face::Named(name) => name,
            Face::Emoji(emoji) => {
                let font = EMOJI_FONT.map(SharedString::new_static);
                let size = self.size.to_pixels(window.rem_size());
                return div()
                    .size(size)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .text_size(size * EMOJI_SCALE)
                    .line_height(relative(1.))
                    .whitespace_nowrap()
                    .when_some(font, Styled::font_family)
                    .child(emoji)
                    .into_any_element();
            }
        };
        let color = self.color.unwrap_or(window.text_style().color);
        let place = self.place.as_ref();
        let own = place.and_then(|place| theme_icon(cx.theme().source(), place, cx));
        let shape = own.unwrap_or(IconShape::Named(name));
        shape.draw(self.size, color).into_any_element()
    }
}

/// Whether [`Icon::emoji`] shows this as one emoji in its colors. A font from before the version of
/// Unicode that added it does not.
pub fn draws_emoji(emoji: &str, window: &Window) -> bool {
    let style = window.text_style();
    let run = TextRun {
        len: emoji.len(),
        font: EMOJI_FONT.map_or_else(|| style.font(), font),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = IconSize::Large.rems().to_pixels(window.rem_size());
    let line = window.text_system().layout_line(emoji, size, &[run], None);
    let mut glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let first = glyphs.next();
    first.is_some_and(|glyph| glyph.is_emoji && glyph.id.0 != 0) && glyphs.next().is_none()
}
