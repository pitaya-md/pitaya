use gpui::{App, Bounds, Pixels, PromptButton, PromptLevel, SharedString, Task, Window};

use crate::platform;

/// A question or message that the system shows.
#[derive(Clone, Debug)]
pub struct Alert {
    pub title: SharedString,
    pub message: SharedString,
    /// From the one that matters most.
    pub buttons: Vec<AlertButton>,
}

#[derive(Clone, Debug)]
pub struct AlertButton {
    pub label: SharedString,
    pub role: ButtonRole,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonRole {
    /// `enter` presses it.
    Default,
    #[default]
    Normal,
    /// `escape` presses it.
    Cancel,
    /// It loses something for good. The system marks it.
    Destructive,
}

/// Shows an alert on the window and answers with the index of the button that the user presses.
///
/// It is a sheet on macOS and a task dialog on Windows. Elsewhere it is what the app gave to
/// [`App::set_prompt_builder`].
pub fn show_alert(alert: &Alert, window: &mut Window, cx: &mut App) -> Task<Option<usize>> {
    platform::show_alert(alert, window, cx).unwrap_or_else(|| prompt(alert, window, cx))
}

/// Shows an alert's content in a popover that points at `anchor`. It answers with the index of the
/// button that the user presses, or `None` when the user dismisses it. Systems without popovers
/// show an alert.
pub fn show_popover(
    alert: &Alert,
    anchor: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    platform::show_popover(alert, anchor, window, cx).unwrap_or_else(|| prompt(alert, window, cx))
}

/// Asks GPUI, which has Windows show a task dialog.
fn prompt(alert: &Alert, window: &mut Window, cx: &mut App) -> Task<Option<usize>> {
    let is_destructive = alert
        .buttons
        .iter()
        .any(|button| button.role == ButtonRole::Destructive);
    let level = if is_destructive {
        PromptLevel::Warning
    } else {
        PromptLevel::Info
    };
    // A task dialog gives `enter` to its first button, which must not lose something for good.
    let mut order: Vec<usize> = (0..alert.buttons.len()).collect();
    if cfg!(windows) && is_destructive {
        order.sort_by_key(|&index| alert.buttons[index].role != ButtonRole::Cancel);
    }
    let buttons: Vec<PromptButton> = order
        .iter()
        .map(|&index| &alert.buttons[index])
        .map(|button| match button.role {
            ButtonRole::Default => PromptButton::Ok(button.label.clone()),
            ButtonRole::Cancel => PromptButton::Cancel(button.label.clone()),
            ButtonRole::Normal | ButtonRole::Destructive => {
                PromptButton::Other(button.label.clone())
            }
        })
        .collect();
    let answer = window.prompt(level, &alert.title, Some(&alert.message), &buttons, cx);
    window.spawn(cx, async move |_| order.get(answer.await.ok()?).copied())
}
