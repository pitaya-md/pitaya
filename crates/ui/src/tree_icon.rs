use gpui::{
    AbsoluteLength, App, Hsla, IntoElement, RenderOnce, SharedString, Transformation, Window,
    percentage,
};
use theme::IconPlace;

use crate::{Icon, IconName, IconShape, ThemeContext, theme_icon};

/// What a node of a tree is, which a theme can have icons of its own for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeIcon {
    /// The arrow says enough, so only a theme with an icon for folders shows one.
    Folder,
    /// Most files are notes, so only a theme with an icon for files shows one.
    Note,
    /// With the icon of its kind.
    File(IconName),
    /// A node that opens as a page although it holds others, such as a database. No theme replaces
    /// it.
    Page(IconName),
    /// With an emoji that the user gave it, which no theme replaces.
    Emoji(SharedString),
}

impl TreeIcon {
    pub(crate) fn icon(&self, is_expanded: bool, cx: &App) -> Option<Icon> {
        let (name, place) = match self {
            Self::Folder if is_expanded => (IconName::FolderOpen, IconPlace::OpenFolder),
            Self::Folder => (IconName::Folder, IconPlace::Folder),
            Self::Note => (IconName::FileText, IconPlace::File),
            Self::Emoji(emoji) => return Some(Icon::emoji(emoji.clone())),
            Self::Page(icon) => return Some(Icon::new(*icon)),
            Self::File(icon) => return Some(Icon::new(*icon).place(IconPlace::File)),
        };
        theme_icon(cx.theme().source(), &place, cx)?;
        Some(Icon::new(name).place(place))
    }
}

/// The arrow before a row that can hold others.
#[derive(IntoElement)]
pub struct TreeArrow {
    is_expanded: bool,
    turn: Option<f32>,
    size: AbsoluteLength,
    color: Hsla,
}

impl TreeArrow {
    pub fn new(is_expanded: bool, size: impl Into<AbsoluteLength>, color: Hsla) -> Self {
        Self {
            is_expanded,
            turn: None,
            size: size.into(),
            color,
        }
    }

    /// Draws it between closed, 0, and open, 1. An arrow that a theme has for open nodes does not
    /// turn.
    pub(crate) fn turned(mut self, turn: Option<f32>) -> Self {
        self.turn = turn;
        self
    }
}

impl RenderOnce for TreeArrow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            is_expanded,
            turn,
            size,
            color,
        } = self;
        let theme = cx.theme().source();
        let own = |place| theme_icon(theme, &place, cx);
        let open = is_expanded.then(|| own(IconPlace::OpenArrow)).flatten();
        let closed = own(IconPlace::Arrow);
        if own(IconPlace::OpenArrow).is_none()
            && let Some(turn) = turn
        {
            let shape = closed.unwrap_or(IconShape::Named(IconName::DisclosureRight));
            let turned = Transformation::rotate(percentage(0.25 * turn));
            return shape
                .draw(size, color)
                .with_transformation(turned)
                .into_any_element();
        }
        if open.is_none()
            && is_expanded
            && let Some(closed) = closed
        {
            let turned = Transformation::rotate(percentage(0.25));
            return closed
                .draw(size, color)
                .with_transformation(turned)
                .into_any_element();
        }
        let (name, place) = match is_expanded {
            true => (IconName::DisclosureDown, IconPlace::OpenArrow),
            false => (IconName::DisclosureRight, IconPlace::Arrow),
        };
        Icon::new(name)
            .place(place)
            .size(size)
            .color(color)
            .into_any_element()
    }
}
