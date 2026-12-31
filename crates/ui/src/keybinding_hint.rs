use gpui::{
    Action, App, IntoElement, KeyBinding, KeybindingKeystroke, OperatingSystem, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, px,
};

use crate::{ThemeContext, rems_from_px};

/// The keys that run a command, written as the platform writes them.
#[derive(Clone, IntoElement)]
pub struct KeybindingHint {
    keys: SharedString,
    /// The keys apart from each other, in the order in which they are pressed.
    caps: Vec<SharedString>,
    has_caps: bool,
}

impl KeybindingHint {
    pub fn new(binding: &KeyBinding, cx: &App) -> Self {
        let os = cx.platform_info().os;
        let strokes = binding.keystrokes().iter();
        let strokes: Vec<_> = strokes.map(|stroke| keys_of(stroke, os)).collect();
        let between = if os == OperatingSystem::Mac { "" } else { "+" };
        let keys: Vec<_> = strokes.iter().map(|keys| keys.join(between)).collect();
        Self {
            keys: keys.join(" ").into(),
            caps: strokes.into_iter().flatten().map(Into::into).collect(),
            has_caps: false,
        }
    }

    /// A key that is not a shortcut, such as the one that chooses a row.
    pub fn of_key(key: impl Into<SharedString>) -> Self {
        let key = key.into();
        Self {
            keys: key.clone(),
            caps: vec![key],
            has_caps: true,
        }
    }

    /// Draws each key on a cap of its own.
    pub fn caps(mut self) -> Self {
        self.has_caps = true;
        self
    }

    /// The keys that run `action` where the focus is, if any do.
    pub fn for_action(action: &dyn Action, window: &Window, cx: &App) -> Option<Self> {
        let binding = match window.focused(cx) {
            Some(focus) => window.highest_precedence_binding_for_action_in(action, &focus),
            None => window.highest_precedence_binding_for_action(action),
        }?;
        Some(Self::new(&binding, cx))
    }

    pub fn keys(&self) -> &SharedString {
        &self.keys
    }
}

/// `⌥`, `⌘` and `P` on a Mac, `Ctrl`, `Alt` and `P` elsewhere.
fn keys_of(keystroke: &KeybindingKeystroke, os: OperatingSystem) -> Vec<String> {
    let mut letters = keystroke.key().chars();
    let key: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect();
    if os == OperatingSystem::Mac {
        let text = keystroke.display(os).to_string();
        // GPUI has symbols for some keys, and leaves names such as `f2` as they are.
        return match text.strip_suffix(keystroke.key()) {
            Some(modifiers) => {
                let modifiers = modifiers.chars().map(String::from);
                modifiers.chain([key]).collect()
            }
            None => text.chars().map(String::from).collect(),
        };
    }
    let modifiers = keystroke.modifiers();
    let system_key = if os == OperatingSystem::Windows {
        "Win"
    } else {
        "Super"
    };
    let mut parts: Vec<String> = [
        (modifiers.platform, system_key),
        (modifiers.control, "Ctrl"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
    ]
    .into_iter()
    .filter(|(is_held, _)| *is_held)
    .map(|(_, name)| name.to_owned())
    .collect();
    parts.push(key);
    parts
}

impl RenderOnce for KeybindingHint {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        if self.has_caps {
            let caps = self.caps.into_iter().map(|key| {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(rems_from_px(20.0))
                    .min_w(rems_from_px(20.0))
                    .px(rems_from_px(5.0))
                    .rounded(rems_from_px(6.0))
                    .bg(theme.colors.fill_quiet)
                    .text_size(theme.metrics.font_size - px(2.5))
                    .text_color(theme.colors.text_muted)
                    .child(key)
            });
            return div()
                .flex()
                .flex_none()
                .gap(rems_from_px(3.0))
                .children(caps);
        }
        div()
            .flex_none()
            .text_size(theme.metrics.font_size - px(1.0))
            .text_color(theme.colors.text_muted)
            .child(self.keys)
    }
}
