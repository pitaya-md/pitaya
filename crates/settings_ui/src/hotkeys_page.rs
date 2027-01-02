use gpui::{
    App, AppContext, Context, Entity, IntoElement, KeyBinding, KeystrokeEvent, ParentElement,
    Render, SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder,
};
use language::{Text, tr};
use settings::{Hotkey, Overrides, Shortcut};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, IconName, KeybindingHint, Label,
    TextField, TextFieldEvent, Tone, Tooltip, rems_from_px, show_alert,
};

use crate::{
    Hotkeys, Recorded, SettingsRow, SettingsSection, SettingsStore, VaultConfig, hotkeys::Command,
    recorded,
};

const NEEDS_MODIFIER: Text = if cfg!(target_os = "macos") {
    tr!("Add ⌘, ⌃ or ⌥ to this key")
} else {
    tr!("Add Ctrl or Alt to this key")
};

/// Every command with its shortcuts. The user records others, takes them away and resets them.
pub(crate) struct HotkeysPage {
    overrides: Entity<SettingsStore<Overrides>>,
    filter: Entity<TextField>,
    recording: Option<Recording>,
    _subscriptions: [Subscription; 4],
}

/// The next keys become the shortcut of a command.
struct Recording {
    hotkey: Hotkey,
    /// Why the last keys cannot be a shortcut.
    problem: Option<SharedString>,
    _keystrokes: Subscription,
}

impl HotkeysPage {
    pub fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overrides = config.read(cx).hotkeys.clone();
        let filter = cx.new(|cx| {
            TextField::search(tr!("Search shortcuts"), window, cx)
                .placeholder(tr!("Search shortcuts"))
        });
        let subscriptions = [
            cx.observe(&overrides, |_, _, cx| cx.notify()),
            cx.observe_global::<Hotkeys>(|_, cx| cx.notify()),
            cx.subscribe(&filter, |_, _, event, cx| {
                if *event == TextFieldEvent::Changed {
                    cx.notify();
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.stop_recording(cx);
                }
            }),
        ];
        Self {
            overrides,
            filter,
            recording: None,
            _subscriptions: subscriptions,
        }
    }

    fn record(&mut self, hotkey: Hotkey, window: &Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let own = window.window_handle().window_id();
        let keystrokes = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() != own {
                return;
            }
            cx.stop_propagation();
            // The page is gone only together with this subscription.
            this.update(cx, |this, cx| this.record_keys(event, cx)).ok();
        });
        self.recording = Some(Recording {
            hotkey,
            problem: None,
            _keystrokes: keystrokes,
        });
        cx.notify();
    }

    fn record_keys(&mut self, event: &KeystrokeEvent, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let shortcut = match recorded(&event.keystroke) {
            Recorded::Shortcut(shortcut) => Some(shortcut),
            Recorded::Nothing => None,
            Recorded::Cancelled => return self.stop_recording(cx),
            Recorded::NeedsModifier => {
                recording.problem = Some(NEEDS_MODIFIER.into());
                return cx.notify();
            }
            Recorded::Ignored => return,
        };
        let hotkey = recording.hotkey.clone();
        self.stop_recording(cx);
        self.assign(hotkey, shortcut, cx);
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            cx.notify();
        }
    }

    fn assign(&self, hotkey: Hotkey, shortcut: Option<Shortcut>, cx: &mut Context<Self>) {
        self.overrides.update(cx, |overrides, cx| {
            overrides.update(move |all| all.assign(&hotkey, shortcut.clone()), cx);
        });
    }

    fn reset(&self, hotkey: &Hotkey, cx: &mut Context<Self>) {
        let id = hotkey.id.clone();
        self.overrides.update(cx, |overrides, cx| {
            overrides.update(move |all| all.reset(&id), cx)
        });
    }

    fn reset_all(&self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Alert {
            title: tr!("Reset all shortcuts?").into(),
            message: tr!(
                "The shortcuts that you changed in this vault get their defaults back, on all of \
                 your devices."
            )
            .into(),
            buttons: vec![
                AlertButton {
                    label: tr!("Reset All").into(),
                    role: ButtonRole::Destructive,
                },
                AlertButton {
                    label: tr!("Cancel").into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&question, window, cx);
        let overrides = self.overrides.downgrade();
        cx.spawn(async move |_, cx| {
            if answer.await == Some(0) {
                overrides
                    .update(cx, |overrides, cx| {
                        overrides.update(Overrides::reset_all, cx)
                    })
                    .ok();
            }
        })
        .detach();
    }

    fn row(&self, command: &Command, cx: &Context<Self>) -> SettingsRow {
        let hotkey = command.hotkey();
        let overrides = self.overrides.read(cx).get();
        let recording = self.recording.as_ref();
        let recording = recording.filter(|recording| recording.hotkey.id == hotkey.id);
        let hint = shortcut_text(command, cx);
        let name = match (&recording, &hint) {
            (Some(_), _) => tr!("Type a shortcut…").into(),
            (None, Some(keys)) => keys.clone(),
            (None, None) => tr!("None").into(),
        };
        let record = Button::new(format!("record-{}", hotkey.id), name)
            .tooltip(Tooltip::new(tr!(
                "Shortcut of {label}",
                label = command.label()
            )))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener({
                let hotkey = hotkey.clone();
                let is_recording = recording.is_some();
                move |this, _, window, cx| {
                    if is_recording {
                        this.stop_recording(cx);
                    } else {
                        this.record(hotkey.clone(), window, cx);
                    }
                }
            }));
        let is_changed = overrides.get(&hotkey.id).is_some();
        let reset = is_changed.then(|| {
            let label = tr!("Reset the shortcut of {label}", label = command.label());
            Button::icon_only(format!("reset-{}", hotkey.id), IconName::Undo, label).on_click(
                cx.listener({
                    let hotkey = hotkey.clone();
                    move |this, _, _, cx| this.reset(&hotkey, cx)
                }),
            )
        });
        let problem = recording
            .and_then(|recording| recording.problem.clone())
            .or_else(|| conflicts_text(command, overrides, cx));
        SettingsRow::new(hotkey.id.to_string(), command.label())
            .problem(problem)
            .children(reset)
            .child(record)
    }
}

/// The shortcuts of a command as the system writes them.
fn shortcut_text(command: &Command, cx: &App) -> Option<SharedString> {
    let mut texts: Vec<SharedString> = Vec::new();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    for binding in keymap.bindings().filter(|binding| is_of(command, binding)) {
        let keys = KeybindingHint::new(binding, cx).keys().clone();
        if !texts.contains(&keys) {
            texts.push(keys);
        }
    }
    (!texts.is_empty()).then(|| texts.join(&format!("  {}  ", tr!("or"))).into())
}

fn is_of(command: &Command, binding: &KeyBinding) -> bool {
    command.action.partial_eq(binding.action())
}

fn conflicts_text(command: &Command, overrides: &Overrides, cx: &App) -> Option<SharedString> {
    let all = Hotkeys::commands(cx);
    let hotkeys = || all.iter().map(Command::hotkey);
    let mut names: Vec<SharedString> = Vec::new();
    for keys in overrides.keys(command.hotkey()) {
        for other in overrides.conflicts(keys, command.hotkey(), hotkeys()) {
            let other = all.iter().find(|command| command.hotkey().id == other.id);
            if let Some(other) = other.filter(|other| !names.contains(&other.label())) {
                names.push(other.label());
            }
        }
    }
    (!names.is_empty())
        .then(|| tr!("Also the shortcut of {names}", names = names.join(", ")).into())
}

impl Render for HotkeysPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = self.filter.read(cx).text(cx).trim().to_lowercase();
        let is_shown = |command: &&Command| {
            let texts = [command.label(), command.group(), command.english_label()].map(Some);
            let texts = texts
                .into_iter()
                .chain([shortcut_text(command, cx)])
                .flatten();
            filter.is_empty()
                || texts
                    .into_iter()
                    .any(|text| text.to_lowercase().contains(&filter))
        };
        let mut sections: Vec<(SharedString, Vec<SettingsRow>)> = Vec::new();
        for command in Hotkeys::commands(cx).iter().filter(is_shown) {
            let row = self.row(command, cx);
            match sections
                .iter_mut()
                .find(|(group, _)| *group == command.group())
            {
                Some((_, rows)) => rows.push(row),
                None => sections.push((command.group(), vec![row])),
            }
        }
        let is_empty = sections.is_empty();
        let has_changes = !self.overrides.read(cx).get().is_empty();
        let sections = sections
            .into_iter()
            .map(|(group, rows)| SettingsSection::new(group).children(rows));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .child(self.filter.clone())
            .children(sections)
            .when(is_empty, |page| {
                page.child(Label::new(tr!("No shortcuts found")).tone(Tone::Muted))
            })
            .when(has_changes, |page| {
                let reset = Button::new("reset-all", tr!("Reset All…"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(|this, _, window, cx| this.reset_all(window, cx)));
                page.child(div().flex().child(reset))
            })
    }
}
