use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::{
    ActiveTheme, ControlStyle, Icon, IconSize, Label, LabelSize, ThemeContext, Tone, rems_from_px,
};

pub(crate) struct Styles {
    plain: RowStyles,
    navigation: RowStyles,
    command: RowStyles,
    search_result: RowStyles,
}

struct RowStyles {
    rest: ControlStyle,
    selected: ControlStyle,
}

/// What a theme knows a row by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListRowKind {
    #[default]
    Plain,
    /// In the sidebar, where the page that is open stands out from the others.
    Navigation,
    /// In a palette or a list of suggestions.
    Command,
    SearchResult,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let style = StyleRefinement::default;
        let row = || {
            style()
                .rounded(theme.metrics.row_radius)
                .text_color(colors.text)
        };
        let styles = |text, hooks: Option<(Hook, Hook)>| {
            let mut rest = ControlStyle::new(row().text_color(text))
                .hover(style().bg(colors.fill_quiet).text_color(colors.text))
                .active(style().bg(colors.fill_quiet_strong));
            let mut selected = ControlStyle::new(row().bg(colors.fill_selected));
            if let Some((other, chosen)) = hooks {
                rest = rest.hook(other, theme);
                selected = selected.selected_hook(chosen, &rest, theme);
            } else {
                selected = selected.apart_from(&rest, theme);
            }
            RowStyles {
                rest: rest.focus_ring(theme),
                selected: match hooks {
                    Some((Hook::CommandItem, _)) => selected,
                    _ => selected.outlined_on_picture(theme),
                }
                .focus_ring(theme),
            }
        };
        Self {
            plain: styles(colors.text, None),
            navigation: styles(colors.text_secondary, None),
            command: styles(
                colors.text,
                Some((Hook::CommandItem, Hook::SelectedCommandItem)),
            ),
            search_result: styles(
                colors.text,
                Some((Hook::SearchResult, Hook::SelectedSearchResult)),
            ),
        }
    }
}

struct Detail {
    text: SharedString,
    highlights: Vec<Range<usize>>,
}

/// What the small square behind an icon says about its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconTile {
    /// Something that is there, such as a note.
    Plain,
    /// Something to do.
    Action,
    /// It makes something new.
    Create,
    /// It takes something away.
    Remove,
}

impl IconTile {
    fn draw(self, icon: Icon, theme: &ActiveTheme) -> Div {
        let colors = &theme.colors;
        let (ground, ink) = match self {
            Self::Plain => (colors.surface_raised, colors.text),
            Self::Action => (colors.text, colors.background),
            Self::Create => (colors.accent, colors.text_on_accent),
            Self::Remove => (colors.error, colors.error_on_solid),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(rems_from_px(22.0))
            .rounded(rems_from_px(6.0))
            .bg(ground)
            .when(self == Self::Plain, |tile| {
                tile.shadow(theme.elevations.raised.clone())
            })
            .child(icon.size(IconSize::XSmall).color(ink))
    }
}

/// How much higher a row with a second line is.
const DETAIL_HEIGHT: Pixels = px(18.0);

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A row of a list that is not a tree, such as a search result or a setting.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    label: SharedString,
    highlights: Vec<Range<usize>>,
    detail: Option<Detail>,
    icon: Option<Icon>,
    tile: Option<IconTile>,
    start: Option<AnyElement>,
    is_in_palette: bool,
    is_detail_beside: bool,
    is_strong: bool,
    is_wrapped: bool,
    face: Option<AnyElement>,
    end: Option<AnyElement>,
    is_indented: bool,
    is_selected: bool,
    kind: ListRowKind,
    on_click: Option<ClickHandler>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            highlights: Vec::new(),
            detail: None,
            icon: None,
            tile: None,
            start: None,
            is_in_palette: false,
            is_detail_beside: false,
            is_strong: false,
            is_wrapped: false,
            face: None,
            end: None,
            is_indented: false,
            is_selected: false,
            kind: ListRowKind::Plain,
            on_click: None,
        }
    }

    /// What a screen reader calls the row.
    pub fn name(&self) -> SharedString {
        match &self.detail {
            Some(detail) if !detail.text.is_empty() => {
                format!("{}, {}", self.label, detail.text).into()
            }
            _ => self.label.clone(),
        }
    }

    /// How high a row is, with a second line or without one.
    pub fn height(has_detail: bool, cx: &App) -> Pixels {
        let height = cx.theme().metrics.row_height;
        if has_detail {
            height + cx.theme().metrics.scaled(DETAIL_HEIGHT)
        } else {
            height
        }
    }

    /// Marks ranges of bytes of the label, such as what matches a search.
    pub fn highlights(mut self, ranges: Vec<Range<usize>>) -> Self {
        self.highlights = ranges;
        self
    }

    /// Adds a second, quieter line with its own marked ranges. Every row with one has the same
    /// height, even when the line is empty.
    pub fn detail(mut self, text: impl Into<SharedString>, highlights: Vec<Range<usize>>) -> Self {
        self.detail = Some(Detail {
            text: text.into(),
            highlights,
        });
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Puts the icon on a small square of a color.
    pub fn tile(mut self, tile: IconTile) -> Self {
        self.tile = Some(tile);
        self
    }

    /// Shows something before the icon and the label, such as a button that opens the row.
    pub fn start(mut self, start: impl IntoElement) -> Self {
        self.start = Some(start.into_any_element());
        self
    }

    /// Shows the [`detail`](Self::detail) after the label instead of below it. The row is then as
    /// high as one without it.
    pub fn detail_beside(mut self) -> Self {
        self.is_detail_beside = true;
        self
    }

    /// Lays the row out as in the palettes: the icon on a [tile](Self::tile), and the
    /// [`detail`](Self::detail) after the label instead of below it. All these rows are as high.
    pub fn in_palette(mut self) -> Self {
        self.is_in_palette = true;
        self.is_detail_beside = true;
        self.tile = self.tile.or(Some(IconTile::Plain));
        self
    }

    /// How high a row [in a palette](Self::in_palette) is. Whole pixels, so that a list of them is
    /// as high as their sum.
    pub fn palette_height(cx: &App) -> Pixels {
        (Self::height(false, cx) + cx.theme().metrics.scaled(px(4.0))).round()
    }

    /// Makes the label stand out from the rows below, as the title of a group does.
    pub fn strong(mut self) -> Self {
        self.is_strong = true;
        self
    }

    /// Gives the label a second line where it needs one, in a list whose rows differ in height.
    pub fn wrapped(mut self) -> Self {
        self.is_wrapped = true;
        self
    }

    /// Says that the row belongs to the one with an icon above it.
    pub fn indented(mut self) -> Self {
        self.is_indented = true;
        self
    }

    /// Shows an element in the place of the label, such as a chip with the same text.
    pub fn face(mut self, face: impl IntoElement) -> Self {
        self.face = Some(face.into_any_element());
        self
    }

    /// Shows something at the end of the row, such as a count or a button.
    pub fn end(mut self, end: impl IntoElement) -> Self {
        self.end = Some(end.into_any_element());
        self
    }

    pub fn selected(mut self, is_selected: bool) -> Self {
        self.is_selected = is_selected;
        self
    }

    pub fn kind(mut self, kind: ListRowKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ListRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let styles = cx.styles();
        let theme = cx.theme();
        let style = match self.kind {
            ListRowKind::Plain => &styles.list_row.plain,
            ListRowKind::Navigation => &styles.list_row.navigation,
            ListRowKind::Command => &styles.list_row.command,
            ListRowKind::SearchResult => &styles.list_row.search_result,
        };
        let style = if self.is_selected {
            &style.selected
        } else {
            &style.rest
        };
        let name = self.name();
        let height = if self.is_in_palette {
            Self::palette_height(cx)
        } else {
            Self::height(self.detail.is_some() && !self.is_detail_beside, cx)
        };
        let detail = self.detail.filter(|detail| !detail.text.is_empty());
        let label = Label::new(self.label).highlights(self.highlights);
        let label = label.when(self.is_strong, |label| label.weight(FontWeight::SEMIBOLD));
        let detail = detail.map(|detail| {
            Label::new(detail.text)
                .size(LabelSize::Small)
                .tone(Tone::Muted)
                .highlights(detail.highlights)
        });
        let words = div().flex_1().min_w_0();
        let words = if let Some(face) = self.face {
            words.flex().child(face)
        } else if self.is_detail_beside {
            words
                .flex()
                .items_center()
                .gap(rems_from_px(10.0))
                .child(div().flex_none().max_w_full().min_w_0().child(label))
                .children(detail.map(|detail| div().flex_1().min_w_0().child(detail)))
        } else if self.is_wrapped {
            words
                .py(rems_from_px(6.0))
                .child(label.lines(2).tone(Tone::Secondary))
        } else {
            words.child(label).children(detail)
        };
        let row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(rems_from_px(8.0))
            .w_full()
            .map(|row| {
                if self.is_wrapped {
                    row.min_h(height)
                } else {
                    row.h(height)
                }
            })
            .pl(rems_from_px(if self.is_indented { 34.0 } else { 10.0 }))
            .pr(rems_from_px(10.0))
            .role(Role::ListItem)
            .aria_label(name)
            .aria_selected(self.is_selected)
            .children(self.start)
            .children(self.icon.map(|icon| match self.tile {
                Some(tile) if !icon.is_emoji() => tile.draw(icon, theme).into_any_element(),
                _ => icon.color(theme.colors.text_muted).into_any_element(),
            }))
            .child(words)
            .children(self.end);
        match self.on_click {
            Some(on_click) => style
                .apply(row, window)
                .focusable()
                .tab_stop(true)
                .on_click(move |event, window, cx| on_click(event, window, cx))
                .into_any_element(),
            None => style.apply_rest(row).into_any_element(),
        }
    }
}
