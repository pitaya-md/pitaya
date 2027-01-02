//! What the screens of the page are made of, also those of an account.

use std::{
    env,
    path::Path,
    sync::{Arc, LazyLock},
};

use gpui::{
    App, Div, FontWeight, Hsla, Image, ImageFormat, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, Rems, RenderOnce, SharedString, Styled, StyledImage, Window, div, img,
    px, relative,
};
use jiff::{Timestamp, ToSpan, Zoned, tz::TimeZone};
use language::{Text, long_date, long_date_with_year, tr};
use settings::AppearanceSettings;
use settings_ui::theme_for;
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, IconSize, Label, LabelSize, Switch,
    ThemeContext, Tone, hsla, rems_from_px,
};

use crate::motion::Screen;

/// How wide lists and choices are.
pub const WIDTH: f32 = 400.;
/// How wide fields are.
pub const FIELD_WIDTH: f32 = 320.;
/// The side of a [`tile`] in a line.
pub const TILE: f32 = 28.;
/// The side of the tile above a question.
pub(crate) const PICTURE: f32 = 36.;
const BUTTON_WIDTH: f32 = 120.;
const PAPER_RADIUS: Rems = rems_from_px(8.);
const LOGO_HEIGHT: f32 = 44.;

static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let bytes = include_bytes!("../assets/pitaya.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes))
});

pub fn logo() -> Div {
    div().mb(rems_from_px(14.)).child(fruit(LOGO_HEIGHT))
}

fn fruit(height: f32) -> impl IntoElement {
    img(LOGO.clone())
        .h(rems_from_px(height))
        .w(rems_from_px(height * 700. / 990.))
        .object_fit(ObjectFit::Contain)
}

/// The tile of the app itself.
pub(crate) fn own_tile(cx: &App) -> Div {
    ground(PICTURE, cx.theme().colors.fill_quiet_strong).child(fruit(PICTURE * 0.6))
}

fn ground(size: f32, color: Hsla) -> Div {
    div()
        .flex_none()
        .size(rems_from_px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems_from_px(size * 0.29))
        .bg(color)
}

pub fn named(id: impl Into<SharedString>) -> Div {
    let id = id.into();
    div().debug_selector(move || id.to_string())
}

/// The words of a screen: its question, and what helps to answer it.
pub fn screen(title: impl Into<SharedString>, text: impl Into<SharedString>) -> [Div; 2] {
    let title = div()
        .max_w(rems_from_px(WIDTH))
        .text_size(rems_from_px(20.))
        .line_height(relative(1.25))
        .font_weight(FontWeight::MEDIUM)
        .text_center()
        .child(title.into());
    let text = div()
        .mt(rems_from_px(4.))
        .max_w(rems_from_px(WIDTH))
        .line_height(relative(1.5))
        .text_center()
        .child(text.into());
    [title, text]
}

/// A screen, with what went wrong below its question.
pub fn question(
    [title, text]: [Div; 2],
    picture: Option<Div>,
    problem: Option<SharedString>,
    cx: &App,
) -> Screen {
    let problem = problem.map(|problem| {
        named("start.problem")
            .mt(rems_from_px(16.))
            .max_w(rems_from_px(WIDTH))
            .text_center()
            .text_color(Tone::Error.color(cx.theme()))
            .child(problem)
    });
    let text = div()
        .flex()
        .flex_col()
        .items_center()
        .child(text.text_color(cx.theme().colors.text_secondary))
        .children(problem);
    Screen::default().children(picture).child(title).child(text)
}

/// The tile above the question of a screen.
pub fn picture(icon: IconName, is_main: bool, cx: &App) -> Div {
    tile(icon, PICTURE, is_main, cx).mb(rems_from_px(12.))
}

pub fn line(cx: &App) -> Div {
    div().h(px(1.)).bg(cx.theme().colors.border_subtle)
}

/// The quiet ways on, below everything else.
pub fn links() -> Div {
    div().mt(rems_from_px(12.)).flex().gap(rems_from_px(4.))
}

pub fn form() -> Div {
    div()
        .w(rems_from_px(FIELD_WIDTH))
        .max_w_full()
        .mt(rems_from_px(18.))
        .flex()
        .flex_col()
        .gap(rems_from_px(12.))
}

/// A few quiet words, on as many lines as they need.
pub fn note(text: impl Into<SharedString>) -> Div {
    div()
        .max_w(rems_from_px(WIDTH))
        .mt(rems_from_px(10.))
        .child(Quiet(text.into()))
}

/// What a person has to know before they lose something for good.
pub fn caution(text: impl Into<SharedString>, cx: &App) -> Div {
    let color = Tone::Warning.color(cx.theme());
    let icon = Icon::new(IconName::TriangleWarning)
        .size(IconSize::Small)
        .color(color);
    div()
        .max_w(rems_from_px(FIELD_WIDTH))
        .mt(rems_from_px(12.))
        .flex()
        .gap(rems_from_px(8.))
        .line_height(relative(1.5))
        .text_color(color)
        .child(div().flex_none().pt(rems_from_px(2.)).child(icon))
        .child(div().flex_1().min_w_0().child(text.into()))
}

#[derive(IntoElement)]
struct Quiet(SharedString);

impl RenderOnce for Quiet {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .text_size(small(cx))
            .line_height(relative(1.5))
            .text_color(Tone::Secondary.color(cx.theme()))
            .text_center()
            .child(self.0)
    }
}

/// Where a new folder goes.
pub fn location(folder: &Path, change: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Div {
    let change = Button::new("start.change", tr!("Change…"))
        .variant(ButtonVariant::Ghost)
        .size(ControlSize::Small)
        .on_click(move |_, window, cx| change(window, cx));
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(8.))
        .min_h(theme.metrics.control_height)
        .pl(rems_from_px(12.))
        .pr(rems_from_px(4.))
        .rounded_full()
        .bg(theme.colors.fill_quiet)
        .child(Icon::new(IconName::Folder).color(theme.colors.text_secondary))
        .child(div().flex_1().min_w_0().child(Label::new(shown(folder))))
        .child(named("start.change").child(change))
}

/// The path as people write it, with `~` for their own folder.
pub(crate) fn shown(path: &Path) -> String {
    let home = env::home_dir().filter(|home| !home.as_os_str().is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// "Today", "Yesterday" or a date.
pub fn day(time: Timestamp) -> String {
    let day = time.to_zoned(TimeZone::system()).date();
    let today = Zoned::now().date();
    if day == today {
        return tr!("Today").to_string();
    }
    if day.checked_add(1.day()).ok() == Some(today) {
        return tr!("Yesterday").to_string();
    }
    let (month, number) = (day.month().unsigned_abs(), day.day().unsigned_abs());
    match day.year() == today.year() {
        true => long_date(month, number),
        false => long_date_with_year(day.year(), month, number),
    }
}

pub fn small(cx: &App) -> Pixels {
    cx.theme().metrics.font_size - px(1.)
}

/// Lines in one frame.
pub fn frame(cx: &App) -> Div {
    div()
        .w(rems_from_px(WIDTH))
        .max_w_full()
        .mt(rems_from_px(18.))
        .flex()
        .flex_col()
        .rounded(cx.theme().metrics.radius)
        .border_1()
        .border_color(cx.theme().colors.border)
        .overflow_hidden()
}

/// A tile with an icon, for what a line or a screen is about.
pub fn tile(icon: IconName, size: f32, is_main: bool, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let (color, ink) = match is_main {
        true => (colors.accent_subtle, colors.accent_text),
        false => (colors.fill_quiet_strong, colors.text),
    };
    ground(size, color).child(Icon::new(icon).size(IconSize::Small).color(ink))
}

/// One of the ways on, as a line in a [`frame`].
pub fn way(
    id: impl Into<SharedString>,
    icon: impl IntoElement,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    press: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let (id, label) = (id.into(), label.into());
    let secondary = cx.theme().colors.text_secondary;
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            Label::new(label.clone())
                .weight(FontWeight::MEDIUM)
                .tone(Tone::Default),
        )
        .child(
            Label::new(detail)
                .size(LabelSize::Small)
                .weight(FontWeight::NORMAL)
                .tone(Tone::Secondary),
        );
    let face = div()
        .w_full()
        .flex()
        .items_center()
        .gap(rems_from_px(10.))
        .py(rems_from_px(8.))
        .child(icon)
        .child(words)
        .child(Icon::new(IconName::ChevronRight).color(secondary));
    named(id.clone()).child(
        Button::content(id, label, face)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| press(window, cx)),
    )
}

/// A quiet way to somewhere else, in a line of text.
pub fn link(
    id: &'static str,
    label: impl Into<SharedString>,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    named(id).child(
        Button::new(id, label)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(move |_, window, cx| press(window, cx)),
    )
}

/// The button that goes on.
pub fn main_button(
    id: &'static str,
    label: impl Into<SharedString>,
    is_ready: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let button = Button::new(id, label)
        .disabled(!is_ready)
        .on_click(move |_, window, cx| press(window, cx));
    named(id)
        .mt(rems_from_px(20.))
        .min_w(rems_from_px(BUTTON_WIDTH))
        .flex()
        .flex_col()
        .child(button)
}

pub fn field(label: impl Into<SharedString>) -> Div {
    let label = Label::new(label).weight(FontWeight::MEDIUM);
    div().flex().flex_col().gap(rems_from_px(6.)).child(label)
}

/// A switch with what it does.
pub fn option(
    id: &'static str,
    label: Text,
    text: Text,
    is_on: bool,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let switch = Switch::new(id, label, is_on).hide_label().on_toggle(toggle);
    let text = div()
        .text_size(small(cx))
        .text_color(cx.theme().colors.text_secondary)
        .line_height(relative(1.45))
        .child(text.as_str());
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Label::new(label).weight(FontWeight::MEDIUM))
                .child(text),
        )
        .child(named(id).child(switch))
}

/// The colors of a note, for a small picture of one.
#[derive(Clone, Copy)]
pub(crate) struct Paper {
    ground: Hsla,
    ink: Hsla,
    link: Hsla,
}

impl Paper {
    pub(crate) fn new(is_dark: bool) -> Self {
        let theme = theme_for(&AppearanceSettings::default(), &[], is_dark);
        let colors = &theme.tokens.semantic;
        Self {
            ground: hsla(colors.bg.primary),
            ink: hsla(colors.text.primary),
            link: hsla(colors.link.default),
        }
    }

    pub(crate) fn draw(self) -> Div {
        div()
            .size_full()
            .overflow_hidden()
            .p(rems_from_px(10.))
            .rounded(PAPER_RADIUS)
            .bg(self.ground)
            .text_color(self.ink)
            .text_size(rems_from_px(7.))
            .line_height(relative(1.55))
            .child(
                div()
                    .mb(rems_from_px(3.))
                    .text_size(rems_from_px(10.))
                    .line_height(relative(1.25))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("Memory and sleep").as_str()),
            )
            .child(
                tr!("Sleep is not a break from studying. It is when the brain decides what stays.")
                    .as_str(),
            )
            .child(
                div()
                    .text_color(self.link)
                    .child(tr!("Neuroscience class").as_str()),
            )
    }

    /// This note with the right half of another one over it.
    pub(crate) fn draw_beside(self, other: Self) -> Div {
        let right = other.draw().absolute().top_0().right_0().w(relative(2.));
        let half = div()
            .absolute()
            .top_0()
            .right_0()
            .w_1_2()
            .h_full()
            .overflow_hidden()
            .child(right);
        div().relative().size_full().child(self.draw()).child(half)
    }
}
