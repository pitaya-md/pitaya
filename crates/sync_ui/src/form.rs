//! The parts of a page of the settings that asks a server.

use std::sync::Arc;

use gpui::{
    App, AppContext, Div, FontWeight, Image, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, SharedString, Styled, StyledImage, Task, Window, div, img,
};
use jiff::{Timestamp, tz::TimeZone};
use language::{Text, decimal, short_date, tr};
use settings_ui::SettingsRow;
use sync::Role;
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, Label, ThemeContext, rems_from_px,
    show_alert,
};

/// A row whose control is a text field.
pub fn field(
    id: &'static str,
    label: impl Into<SharedString>,
    field: impl IntoElement,
) -> SettingsRow {
    let field = div()
        .debug_selector(|| id.to_owned())
        .w(rems_from_px(230.))
        .child(field);
    SettingsRow::new(id, label).child(field)
}

/// Buttons at the end of a form, with what went wrong before them.
pub fn buttons(
    id: &'static str,
    problem: Option<&SharedString>,
    buttons: impl IntoIterator<Item = Div>,
) -> SettingsRow {
    SettingsRow::new(id, "")
        .problem(problem.cloned())
        .children(buttons)
}

pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    is_primary: bool,
    is_disabled: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let variant = if is_primary {
        ButtonVariant::Default
    } else {
        ButtonVariant::Secondary
    };
    let id = id.into();
    let button = Button::new(id.clone(), label)
        .variant(variant)
        .disabled(is_disabled)
        .on_click(move |_, window, cx| press(window, cx));
    div().debug_selector(|| id.to_string()).child(button)
}

/// The first letters of the first and the last word of a name.
fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next();
    let letters = first.into_iter().chain(words.next_back());
    let letters = letters.filter_map(|word| word.chars().next());
    letters.flat_map(char::to_uppercase).collect()
}

/// The photo of a person, or their initials.
pub fn face(photo: Option<Arc<Image>>, name: &str, size: Pixels, cx: &App) -> Div {
    let place = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size)
        .rounded_full()
        .bg(cx.theme().colors.accent_subtle);
    let color = cx.theme().colors.accent_text;
    let initial: SharedString = initials(name).into();
    let initial = move || {
        div()
            .text_size(size * 0.38)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(initial.clone())
    };
    let Some(photo) = photo else {
        return place.child(initial());
    };
    let photo = img(photo).size_full().rounded_full();
    let photo = photo.with_fallback(move || {
        let place = div().flex().size_full().items_center().justify_center();
        place.child(initial()).into_any_element()
    });
    place.child(photo.object_fit(ObjectFit::Cover))
}

pub fn time(at: Timestamp) -> String {
    let at = at.to_zoned(TimeZone::system());
    let day = short_date(at.month().unsigned_abs(), at.day().unsigned_abs());
    format!("{day}, {}", at.strftime("%H:%M"))
}

/// The size of files as people read it, with one digit after the point below ten.
pub(crate) fn size(bytes: u64) -> String {
    size_in_steps(bytes, 1000.)
}

/// The space on the server, whose limits are powers of two.
pub fn space(bytes: u64) -> String {
    size_in_steps(bytes, 1024.)
}

fn size_in_steps(bytes: u64, step: f64) -> String {
    let mut left = bytes as f64;
    let mut units = [tr!("bytes").as_str(), "KB", "MB", "GB", "TB"]
        .into_iter()
        .peekable();
    while let Some(unit) = units.next() {
        if left < step || units.peek().is_none() {
            return match left < 10. && left.fract() >= 0.05 {
                true => format!("{} {unit}", decimal(left)),
                false => format!("{left:.0} {unit}"),
            };
        }
        left /= step;
    }
    String::new()
}

/// A field below its name.
pub(crate) fn labelled(id: &'static str, label: Text, field: impl IntoElement) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .child(Label::new(label))
        .child(div().debug_selector(|| id.to_owned()).child(field))
}

/// Asks before something that cannot be undone.
pub fn confirm(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    action: Text,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    let alert = Alert {
        title: title.into(),
        message: message.into(),
        buttons: vec![
            AlertButton {
                label: action.into(),
                role: ButtonRole::Destructive,
            },
            AlertButton {
                label: tr!("Cancel").into(),
                role: ButtonRole::Cancel,
            },
        ],
    };
    let answer = show_alert(&alert, window, cx);
    cx.background_spawn(async move { answer.await == Some(0) })
}

pub fn role_name(role: Role) -> Text {
    match role {
        Role::Owner => tr!("Owner"),
        Role::Admin => tr!("Admin"),
        Role::Editor => tr!("Editor"),
        Role::Viewer => tr!("Viewer"),
        Role::Guest => tr!("Guest"),
        Role::Unknown => tr!("Member"),
    }
}
