use gpui::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, Refineable, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder,
};
use markdown::Date;
use properties::{BaseType, BuiltInType, Color, PropertyType, PropertyTypes, ResolvedProperty};
use theme::Hook;
use ui::{ActiveTheme, IconName, ThemeContext, css_color, hsla, rems_from_px};

/// The icon of a type. One that a plugin adds has its own, or that of what it is
/// based on when the app does not have it.
pub fn type_icon(kind: &PropertyType, types: &PropertyTypes) -> IconName {
    match kind {
        PropertyType::BuiltIn(BuiltInType::CreatedBy | BuiltInType::LastEditedBy) => {
            return IconName::User;
        }
        PropertyType::BuiltIn(BuiltInType::LastEditedTime) => return IconName::History,
        PropertyType::BuiltIn(BuiltInType::Id) => return IconName::Hash,
        PropertyType::Custom(_) => {
            let own = types
                .info(kind)
                .and_then(|info| IconName::from_lucide(info.icon));
            if let Some(icon) = own {
                return icon;
            }
        }
        PropertyType::BuiltIn(_) => {}
    }
    match types.base(kind) {
        Some(BaseType::Text) => IconName::Text,
        Some(BaseType::Number) => IconName::Hash,
        Some(BaseType::Select) => IconName::CircleChevronDown,
        Some(BaseType::Tags) => IconName::Tag,
        Some(BaseType::Person) => IconName::User,
        Some(BaseType::Date) => IconName::Calendar,
        Some(BaseType::Checkbox) => IconName::SquareCheck,
        Some(BaseType::Url) => IconName::Link,
        Some(BaseType::Email) => IconName::Mail,
        Some(BaseType::Phone) => IconName::Phone,
        None => IconName::CircleWarning,
    }
}

pub fn property_icon(property: &ResolvedProperty, types: &PropertyTypes) -> IconName {
    match property {
        ResolvedProperty::List { .. } => IconName::ListUnordered,
        property => type_icon(&property.kind(), types),
    }
}

/// The name to show. Without a definition the tags have only their key.
pub fn property_name(property: &ResolvedProperty) -> &str {
    match property {
        ResolvedProperty::Tags => "Tags",
        property => property.name(),
    }
}

/// A named color keeps its hue in every theme, which says how light and how strong it is.
pub fn option_color(color: Color, theme: &ActiveTheme) -> Hsla {
    let with_hue = |degrees: f32| Hsla {
        h: degrees / 360.0,
        ..theme.colors.error
    };
    match color {
        Color::Blue => with_hue(214.0),
        Color::Green => theme.colors.success,
        Color::Red => theme.colors.error,
        Color::Amber => theme.colors.warning,
        Color::Gray => theme.colors.text_muted,
        Color::Purple => with_hue(268.0),
        Color::Pink => with_hue(315.0),
        Color::Teal => with_hue(180.0),
        Color::Custom([red, green, blue]) => {
            gpui::rgb(u32::from_be_bytes([0, red, green, blue])).into()
        }
    }
}

pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::Blue => "Blue",
        Color::Green => "Green",
        Color::Red => "Red",
        Color::Amber => "Amber",
        Color::Gray => "Gray",
        Color::Purple => "Purple",
        Color::Pink => "Pink",
        Color::Teal => "Teal",
        Color::Custom(_) => "Custom",
    }
}

pub(crate) const CHIP_HEIGHT: f32 = 22.;

/// What a chip of one color is drawn with. The person may have chosen any color, also one that
/// nobody could read or tell from the page.
#[derive(Clone, Copy, Debug)]
struct Tint {
    fill: Hsla,
    text: Hsla,
    dot: Hsla,
}

impl Tint {
    fn of(color: Hsla, theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        Self::new(color, colors.background, colors.text, theme.is_dark())
    }

    fn new(color: Hsla, page: Hsla, ink: Hsla, is_dark: bool) -> Self {
        const LEAST_TEXT_CONTRAST: f32 = 4.5;
        let page = css::Color {
            alpha: 1.,
            ..css_color(page)
        };
        let (share, least_mark_contrast) = if is_dark { (28., 2.2) } else { (20., 1.5) };
        let mark = css_color(color).readable_on(page, least_mark_contrast);
        let fill = mark.mix(page, share);
        let text = mark.mix(css_color(ink), 40.);
        Self {
            fill: hsla(mark).opacity(share / 100.),
            text: hsla(text.readable_on(fill, LEAST_TEXT_CONTRAST)),
            dot: hsla(mark.readable_on(fill, 1.5)),
        }
    }
}

/// A small label, such as an option, which has a dot of its color, or a tag.
#[derive(Clone, IntoElement)]
pub struct Chip {
    label: SharedString,
    color: Option<Hsla>,
    is_tag: bool,
    may_shrink: bool,
}

impl Chip {
    pub fn new(label: impl Into<SharedString>, color: Option<Hsla>) -> Self {
        Self {
            label: label.into(),
            color,
            is_tag: false,
            may_shrink: false,
        }
    }

    /// Cuts the label off where there is no room for all of it.
    pub(crate) fn may_shrink(mut self) -> Self {
        self.may_shrink = true;
        self
    }

    /// The label of a tag, which themes can style.
    pub fn tag(label: impl Into<SharedString>, color: Option<Hsla>) -> Self {
        Self {
            is_tag: true,
            ..Self::new(label, color)
        }
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        let tint = self.color.map(|color| Tint::of(color, theme));
        let (fill, text) = match tint {
            Some(tint) => (tint.fill, tint.text),
            None if self.is_tag => (colors.tag, colors.tag_text),
            None => (colors.fill_quiet_strong, colors.text),
        };
        let dot = tint.filter(|_| !self.is_tag).map(|tint| {
            let dot = div().flex_none().size(rems_from_px(7.)).rounded_full();
            dot.bg(tint.dot)
        });
        let mut chip = div()
            .flex()
            .map(|chip| match self.may_shrink {
                true => chip.min_w(rems_from_px(CHIP_HEIGHT)).overflow_hidden(),
                false => chip.flex_none(),
            })
            .items_center()
            .gap(rems_from_px(5.))
            .max_w_full()
            .h(rems_from_px(CHIP_HEIGHT))
            .px(rems_from_px(8.))
            .rounded_full()
            .bg(fill)
            .text_color(text)
            .text_size(rems_from_px(13.))
            .font_weight(FontWeight::NORMAL)
            .children(dot)
            .child(div().min_w_0().truncate().child(self.label));
        if self.is_tag
            && let Some(hook) = theme.hook(Hook::NotePropertyTagChip)
        {
            chip.style().refine(&hook.rest);
        }
        chip
    }
}

/// A dot that shows a color in a list or on a button.
pub fn color_dot(color: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .size(rems_from_px(9.))
        .rounded_full()
        .bg(color)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The colors that tell people and notes without a picture apart.
const TINTS: [Color; 4] = [Color::Pink, Color::Amber, Color::Purple, Color::Green];

/// A color that the same name always has.
pub fn tint(name: &str, theme: &ActiveTheme) -> Hsla {
    let sum = name.bytes().fold(0usize, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    option_color(TINTS[sum % TINTS.len()], theme)
}

fn initials(name: &str) -> SharedString {
    let words = name.split_whitespace();
    let letters = words.filter_map(|word| word.chars().next()).take(2);
    letters
        .flat_map(char::to_uppercase)
        .collect::<String>()
        .into()
}

/// The initials of a person in a circle, and the name.
pub(crate) fn person(name: String, theme: &ActiveTheme) -> AnyElement {
    let color = tint(&name, theme);
    let circle = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rems_from_px(22.))
        .rounded_full()
        .bg(color.opacity(0.18))
        .text_color(theme.colors.text.blend(color.opacity(0.72)))
        .text_size(rems_from_px(9.))
        .font_weight(FontWeight::BOLD)
        .child(initials(&name));
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(rems_from_px(8.))
        .child(circle)
        .child(div().min_w_0().truncate().child(name))
        .into_any_element()
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// A date this near is clear without its year.
const NEAR_DAYS: i64 = 180;

/// "Tomorrow", "Fri" in the next days, "Jan 12" when it is near, and the whole date for all others.
pub(crate) fn near_date(date: Date, today: Date) -> String {
    match today.days_until(date) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        2..=6 => WEEKDAYS[usize::from(date.weekday()) % WEEKDAYS.len()].to_owned(),
        days if days.abs() <= NEAR_DAYS => {
            let month = MONTHS[(usize::from(date.month()) + 11) % MONTHS.len()];
            format!("{month} {}", date.day())
        }
        _ => short_date(date),
    }
}

/// "Dec 25, 2026".
pub fn short_date(date: Date) -> String {
    let month = MONTHS[(usize::from(date.month()) + 11) % MONTHS.len()];
    format!("{month} {}, {}", date.day(), date.year())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_of_any_color_can_be_read() {
        let pages = [(0xfffefc, 0x1d1c1a, false), (0x1b1b1a, 0xf5f4f0, true)];
        let steps = || (0..=255).step_by(51);
        for (page, ink, is_dark) in pages {
            for (red, green) in steps().flat_map(|red| steps().map(move |green| (red, green))) {
                for blue in steps() {
                    let color = gpui::rgb((red << 16) | (green << 8) | blue).into();
                    let page = Hsla::from(gpui::rgb(page));
                    let tint = Tint::new(color, page, gpui::rgb(ink).into(), is_dark);
                    let fill = css_color(page.blend(tint.fill));
                    assert!(css_color(tint.text).contrast(fill) >= 4.4, "{color:?}");
                    assert!(css_color(tint.dot).contrast(fill) >= 1.4, "{color:?}");
                }
            }
        }
    }
}
