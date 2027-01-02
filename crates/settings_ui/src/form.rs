use std::{cell::Cell, rc::Rc};

use css::RelativeLength;
use gpui::{
    AnyElement, App, Bounds, Div, FocusHandle, FontWeight, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Rems, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};
use settings::Field;
use theme::Hook;
use ui::{
    Button, ButtonVariant, Icon, IconName, IconSize, Label, LabelSize, ThemeContext, Tone, Tooltip,
    rems_from_px,
};

/// The part of the settings window that its rows scroll in, and the row that search found.
#[derive(Clone, Default)]
pub(crate) struct Scrolled {
    pub handle: ScrollHandle,
    pub found: Option<SharedString>,
}

impl Global for Scrolled {}

/// Rows of a settings page that belong together, in one box.
#[derive(IntoElement)]
pub struct SettingsSection {
    title: Option<SharedString>,
    footer: Option<SharedString>,
    actions: Vec<AnyElement>,
    rows: Vec<AnyElement>,
}

impl SettingsSection {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: Some(title.into()),
            ..Self::untitled()
        }
    }

    pub fn untitled() -> Self {
        Self {
            title: None,
            footer: None,
            actions: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Shows something at the end of the title, such as a button that adds a row.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// Explains something below the box.
    pub fn footer(mut self, footer: impl Into<SharedString>) -> Self {
        self.footer = Some(footer.into());
        self
    }
}

impl ParentElement for SettingsSection {
    fn extend(&mut self, rows: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(rows);
    }
}

/// How far the text of a box is from its edge.
const INSET: Rems = rems_from_px(16.);
/// How far the text of a row with a picture is from the edge of its box.
const PICTURE_SPACE: Rems = rems_from_px(12.);
const ICON_SIZE: Rems = IconSize::Large.rems();

fn length(length: RelativeLength, cx: &App) -> Pixels {
    let base = f32::from(cx.theme().metrics.font_size);
    let length = length.resolve(base);
    px(length.px + length.percent / 100. * base)
}

impl RenderOnce for SettingsSection {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = &cx.theme().source().tokens;
        let colors = &cx.theme().colors;
        let divider = colors.settings_group_divider;
        let rows = self.rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index > 0, |row| {
                    row.child(div().ml(INSET).h(px(1.)).bg(divider))
                })
                .child(row)
        });
        let section = div()
            .rounded(length(tokens.layout.settings_group_radius, cx))
            .bg(colors.settings_group)
            .border_1()
            .border_color(colors.settings_group_border);
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .children(self.title.map(|title| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(rems_from_px(8.))
                    .min_h(rems_from_px(24.))
                    .pl(INSET)
                    .child(
                        Label::new(title)
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM)
                            .tone(Tone::Secondary),
                    )
                    .children(self.actions)
            }))
            .child(
                cx.theme()
                    .refine(section, Hook::SettingsSection)
                    .children(rows),
            )
            .children(
                self.footer
                    .map(|footer| explanation(footer, Tone::Muted, cx).px(INSET)),
            )
    }
}

/// Small text on as many lines as it needs, where a label has only one.
fn explanation(text: SharedString, tone: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.metrics.font_size - px(1.))
        .text_color(tone.color(theme))
        .child(text)
}

/// One setting: what it is at the start, and its control at the end.
///
/// The window scrolls to the row when search finds its id and when the keyboard moves into it.
#[derive(IntoElement)]
pub struct SettingsRow {
    id: SharedString,
    label: SharedString,
    description: Option<SharedString>,
    problem: Option<SharedString>,
    picture: Option<AnyElement>,
    controls: Vec<AnyElement>,
    tooltip: Option<SharedString>,
    on_open: Option<OpenHandler>,
}

type OpenHandler = Rc<dyn Fn(&mut Window, &mut App)>;

impl SettingsRow {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            problem: None,
            picture: None,
            controls: Vec::new(),
            tooltip: None,
            on_open: None,
        }
    }

    pub(crate) fn field(field: Field) -> Self {
        let info = field.info();
        let row = Self::new(info.id, info.label);
        match info.description {
            Some(description) => row.description(description),
            None => row,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Says what is wrong with the setting now.
    pub fn problem(mut self, problem: Option<impl Into<SharedString>>) -> Self {
        self.problem = problem.map(Into::into);
        self
    }

    /// Shows something before the label.
    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.picture = Some(picture.into_any_element());
        self
    }

    pub fn icon(self, icon: IconName) -> Self {
        self.picture(RowIcon(icon))
    }

    /// Says more while the mouse rests on the label.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Makes the row lead to another place.
    pub fn on_open(mut self, on_open: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(on_open));
        self
    }
}

impl ParentElement for SettingsRow {
    fn extend(&mut self, controls: impl IntoIterator<Item = AnyElement>) {
        self.controls.extend(controls);
    }
}

#[derive(IntoElement)]
struct RowIcon(IconName);

impl RenderOnce for RowIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = cx.theme().colors.text_secondary;
        div()
            .flex_none()
            .child(Icon::new(self.0).size(ICON_SIZE).color(color))
    }
}

struct RowState {
    focus: FocusHandle,
    /// Where the row is while the page is at its start.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the window already scrolled here for the focus or the search that is on now.
    is_revealed: Cell<bool>,
}

impl RenderOnce for SettingsRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| RowState {
            focus: cx.focus_handle(),
            bounds: Rc::default(),
            is_revealed: Cell::new(false),
        });
        let state = state.read(cx);
        let scrolled = cx.try_global::<Scrolled>().cloned().unwrap_or_default();
        let is_found = scrolled.found.as_ref() == Some(&self.id);
        let has_keyboard =
            window.last_input_was_keyboard() && state.focus.contains_focused(window, cx);
        let handle = scrolled.handle.clone();
        let is_wanted = is_found || has_keyboard;
        if is_wanted && !state.is_revealed.get() {
            let bounds = Rc::clone(&state.bounds);
            window.on_next_frame(move |window, _| {
                scroll_to(bounds.get(), &scrolled.handle);
                window.refresh();
            });
        }
        state.is_revealed.set(is_wanted);

        let bounds = Rc::clone(&state.bounds);
        let measure = canvas(
            move |area, _, _| {
                // Another row can scroll the page before this one does.
                let origin = area.origin - handle.offset();
                bounds.set(Bounds { origin, ..area });
            },
            |_, (), _, _| {},
        );
        let theme = cx.theme();
        let layout = &theme.source().tokens.layout;
        let description = self
            .description
            .map(|text| explanation(text, Tone::Muted, cx));
        let problem = self.problem.map(|text| {
            explanation(text.clone(), Tone::Error, cx)
                .id("problem")
                .role(Role::Alert)
                .aria_label(text)
        });
        let has_picture = self.picture.is_some();
        let opens = self.on_open.map(|on_open| {
            let button = Button::icon_only("open", IconName::ChevronRight, self.label.clone())
                .variant(ButtonVariant::Ghost)
                .on_click({
                    let on_open = Rc::clone(&on_open);
                    move |_, window, cx| {
                        cx.stop_propagation();
                        on_open(window, cx);
                    }
                });
            (button, on_open)
        });
        let (open_button, on_open) = opens.unzip();
        let hover = theme.colors.fill_quiet;
        let selector = self.id.clone();
        div()
            .id(self.id)
            .debug_selector(move || selector.to_string())
            .track_focus(&state.focus)
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(rems_from_px(16.))
            .gap_y(rems_from_px(6.))
            .min_h(length(layout.settings_row_height, cx))
            .px(INSET)
            .py(rems_from_px(8.))
            .when(has_picture, |row| row.gap_x(PICTURE_SPACE))
            .when_some(on_open, |row, on_open| {
                row.hover(move |row| row.bg(hover))
                    .on_click(move |_, window, cx| on_open(window, cx))
            })
            .when(is_found, |row| row.bg(theme.colors.accent_subtle))
            .child(measure.absolute().inset_0())
            .children(self.picture)
            .child(
                div()
                    .id("label")
                    .flex_1()
                    .min_w(rems_from_px(120.))
                    .when_some(self.tooltip, |label, tooltip| {
                        label.tooltip(Tooltip::new(tooltip).build())
                    })
                    .child(Label::new(self.label))
                    .children(description)
                    .children(problem),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .max_w_full()
                    .items_center()
                    .justify_end()
                    .gap(rems_from_px(8.))
                    .children(self.controls)
                    .children(open_button),
            )
    }
}

/// What a page is about, in one box at its start: the account, the state of sync, or how many
/// templates there are.
#[derive(IntoElement)]
pub struct SettingsSummary {
    title: SharedString,
    detail: SharedString,
    picture: Option<AnyElement>,
    controls: Vec<AnyElement>,
}

impl SettingsSummary {
    pub fn new(title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            picture: None,
            controls: Vec::new(),
        }
    }

    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.picture = Some(picture.into_any_element());
        self
    }

    pub fn icon(self, icon: IconName) -> Self {
        self.picture(RowIcon(icon))
    }
}

impl ParentElement for SettingsSummary {
    fn extend(&mut self, controls: impl IntoIterator<Item = AnyElement>) {
        self.controls.extend(controls);
    }
}

impl RenderOnce for SettingsSummary {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let detail = explanation(self.detail, Tone::Secondary, cx);
        SettingsSection::untitled().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(PICTURE_SPACE)
                .px(INSET)
                .py(rems_from_px(14.))
                .children(self.picture)
                .child(
                    div()
                        .flex_1()
                        .min_w(rems_from_px(120.))
                        .child(Label::new(self.title).weight(FontWeight::MEDIUM))
                        .child(detail),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .max_w_full()
                        .items_center()
                        .justify_end()
                        .gap(rems_from_px(8.))
                        .children(self.controls),
                ),
        )
    }
}

/// Scrolls just as far as it takes to show all of the row, and some space around it.
fn scroll_to(row: Bounds<Pixels>, handle: &ScrollHandle) {
    const SPACE: Pixels = px(24.);
    let area = handle.bounds();
    let mut offset = handle.offset();
    let row = row + offset;
    if row.top() < area.top() + SPACE {
        offset.y += area.top() + SPACE - row.top();
    } else if row.bottom() > area.bottom() - SPACE {
        offset.y -= row.bottom() - (area.bottom() - SPACE);
    } else {
        return;
    }
    offset.y = offset.y.clamp(-handle.max_offset().y, Pixels::ZERO);
    handle.set_offset(offset);
}
