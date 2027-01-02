use std::rc::Rc;

use gpui::{
    Action, App, BorrowAppContext, Global, KeyBinding, KeyBindingContextPredicate, Keystroke,
    SharedString,
};
use language::{Language, Name};
use settings::{Assignment, Hotkey, Overrides, Scope, Shortcut};

/// Something that the user can give a shortcut to.
pub struct Command {
    hotkey: Hotkey,
    label: Name,
    /// The title that the Hotkeys page lists it under.
    group: Name,
    pub action: Box<dyn Action>,
    keys: Vec<SharedString>,
    context: Option<Rc<KeyBindingContextPredicate>>,
    defaults: Vec<KeyBinding>,
}

impl Command {
    /// `id` names the command in `hotkeys.json`, so it never changes. Of a plugin's command it is
    /// `<plugin>:<command>`. No other command may have an equal `action`.
    pub fn new(
        id: &str,
        label: impl Into<Name>,
        group: impl Into<Name>,
        action: Box<dyn Action>,
    ) -> Self {
        Self {
            hotkey: Hotkey {
                id: id.into(),
                scope: Scope::default(),
                defaults: Vec::new(),
            },
            label: label.into(),
            group: group.into(),
            action,
            keys: Vec::new(),
            context: None,
            defaults: Vec::new(),
        }
    }

    /// Adds a default shortcut, written as GPUI does, such as `cmd-shift-t`. `cmd-` is Control where
    /// there is no Command key, and `super-` is the key of the system there.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys.push(keys.into());
        self
    }

    /// Makes the shortcuts work only in some places, which `context` selects.
    pub fn within(mut self, scope: Scope, context: KeyBindingContextPredicate) -> Self {
        self.hotkey.scope = scope;
        self.context = Some(Rc::new(context));
        self
    }

    pub fn label(&self) -> SharedString {
        self.label.text()
    }

    /// Guides use this name.
    pub(crate) fn english_label(&self) -> SharedString {
        self.label.in_language(Language::English).to_owned().into()
    }

    pub fn group(&self) -> SharedString {
        self.group.text()
    }

    pub fn hotkey(&self) -> &Hotkey {
        &self.hotkey
    }

    fn is_action_of(&self, binding: &KeyBinding) -> bool {
        self.action.partial_eq(binding.action())
    }

    fn binding(
        &self,
        keys: &str,
        context: Option<Rc<KeyBindingContextPredicate>>,
        cx: &App,
    ) -> Option<KeyBinding> {
        KeyBinding::load(keys, self.action.boxed_clone(), context, false, None, cx)
            .inspect_err(|error| log::error!("{}: {error}", self.hotkey.id))
            .ok()
    }

    fn default_bindings(&self, cx: &App) -> Vec<KeyBinding> {
        let keys = self.keys.iter();
        // With both keys held on a Mac, it would become the shortcut of something else.
        let has_counterpart =
            |keys: &&SharedString| cx.platform_info().is_mac() || !keys.contains("cmd-ctrl-");
        keys.filter(has_counterpart)
            .map(|keys| keys.replace("cmd-", "secondary-"))
            .filter_map(|keys| self.binding(&keys, self.context.clone(), cx))
            .collect()
    }
}

/// The commands with the shortcuts that they have now.
///
/// A keymap can only be cleared as a whole, so this owns the one of the app: it puts the shortcuts
/// of its commands after the bindings that others make with `cx.bind_keys`. The menu bar takes its
/// keys from the keymap only when it is set, so set it again when this global changes.
#[derive(Default)]
pub struct Hotkeys {
    commands: Vec<Command>,
    /// The bindings that others made.
    others: Vec<KeyBinding>,
    /// How many bindings the keymap had when this last changed it.
    bound: usize,
    overrides: Overrides,
}

impl Global for Hotkeys {}

impl Hotkeys {
    /// Adds commands and binds their keys. A command takes the place of one with the same id.
    pub fn register(commands: impl IntoIterator<Item = Command>, cx: &mut App) {
        let mut commands: Vec<_> = commands.into_iter().collect();
        for command in &mut commands {
            command.defaults = command.default_bindings(cx);
        }
        cx.update_default_global(|this: &mut Self, cx| {
            for command in commands {
                let id = &command.hotkey.id;
                match this.commands.iter_mut().find(|old| old.hotkey.id == *id) {
                    Some(old) => *old = command,
                    None => this.commands.push(command),
                }
            }
            this.bind(cx);
        });
    }

    /// Removes commands, such as those of a plugin that the user turned off. What the user chose
    /// for them stays in the file.
    pub fn unregister(ids: &[impl AsRef<str>], cx: &mut App) {
        cx.update_default_global(|this: &mut Self, cx| {
            this.commands
                .retain(|command| !ids.iter().any(|id| *id.as_ref() == *command.hotkey.id));
            this.bind(cx);
        });
    }

    /// Gives the commands the shortcuts of a vault. There is one keymap for all windows, so call it
    /// when a window becomes active and when the overrides of its vault change.
    pub fn apply(overrides: &Overrides, cx: &mut App) {
        let is_applied = cx.try_global::<Self>().is_some_and(|this| {
            let bound = cx.key_bindings().borrow().bindings().len();
            this.overrides == *overrides && this.bound == bound
        });
        if is_applied {
            return;
        }
        cx.update_default_global(|this: &mut Self, cx| {
            this.overrides.clone_from(overrides);
            this.bind(cx);
        });
    }

    pub fn commands(cx: &App) -> &[Command] {
        cx.try_global::<Self>().map_or(&[], |this| &this.commands)
    }

    fn bind(&mut self, cx: &mut App) {
        let keymap = cx.key_bindings();
        self.others
            .extend(keymap.borrow().bindings().skip(self.bound).cloned());
        for command in &mut self.commands {
            let others = self.others.iter();
            let others = others.filter(|binding| command.action.partial_eq(binding.action()));
            command.hotkey.defaults = others
                .chain(&command.defaults)
                .filter_map(shortcuts)
                .collect();
        }

        let (changed, unchanged): (Vec<_>, Vec<_>) = self.commands.iter().partition(|command| {
            let change = self.overrides.get(&command.hotkey.id);
            change.is_some_and(|change| {
                change.keys != Assignment::Default || change.enabled == Some(false)
            })
        });
        let others = self
            .others
            .iter()
            .filter(|binding| !changed.iter().any(|command| command.is_action_of(binding)));
        let defaults = unchanged.iter().flat_map(|command| &command.defaults);
        let mut bindings: Vec<_> = others.chain(defaults).cloned().collect();
        for command in changed {
            for keys in self.overrides.keys(&command.hotkey) {
                bindings.extend(self.bindings(command, keys, cx));
            }
        }
        self.bound = bindings.len();
        cx.clear_key_bindings();
        cx.bind_keys(bindings);
    }

    /// Binds a shortcut wherever the default ones of the command work.
    fn bindings(&self, command: &Command, keys: &[Shortcut], cx: &App) -> Vec<KeyBinding> {
        let others = self.others.iter();
        let defaults = others
            .filter(|binding| command.is_action_of(binding))
            .chain(&command.defaults);
        let mut contexts = Vec::new();
        for context in defaults.map(KeyBinding::predicate) {
            if !contexts.contains(&context) {
                contexts.push(context);
            }
        }
        if contexts.is_empty() {
            contexts.push(command.context.clone());
        }
        let keys: Vec<_> = keys.iter().map(keystroke).collect();
        let keys = keys.join(" ");
        let contexts = contexts.into_iter();
        contexts
            .filter_map(|context| command.binding(&keys, context, cx))
            .collect()
    }
}

/// What a key means for the field that records a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    Shortcut(Shortcut),
    /// Backspace or Delete alone takes the shortcut away.
    Nothing,
    /// Escape alone leaves everything as it is.
    Cancelled,
    /// The key alone would type text, so it cannot run a command.
    NeedsModifier,
    /// A modifier alone, or a key that shortcuts cannot have.
    Ignored,
}

pub fn recorded(keystroke: &Keystroke) -> Recorded {
    if keystroke.is_modifier_key() {
        return Recorded::Ignored;
    }
    if !keystroke.modifiers.modified() {
        match keystroke.key.as_str() {
            "escape" => return Recorded::Cancelled,
            "backspace" | "delete" => return Recorded::Nothing,
            _ => {}
        }
    }
    match shortcut(keystroke) {
        Some(shortcut) if shortcut.types_text() => Recorded::NeedsModifier,
        Some(shortcut) => Recorded::Shortcut(shortcut),
        None => Recorded::Ignored,
    }
}

/// Keys whose names in GPUI are not the ones in the file.
const NAMES: [(&str, &str); 4] = [
    ("up", "arrowup"),
    ("down", "arrowdown"),
    ("left", "arrowleft"),
    ("right", "arrowright"),
];

/// Characters that are typed without Shift on most keyboards.
const WITHOUT_SHIFT: &str = "0123456789`-=[]\\;',./";

fn shortcuts(binding: &KeyBinding) -> Option<Vec<Shortcut>> {
    let keystrokes = binding.keystrokes().iter();
    keystrokes.map(|keys| shortcut(keys.inner())).collect()
}

/// `None` for a keystroke that the file has no way to write.
fn shortcut(keystroke: &Keystroke) -> Option<Shortcut> {
    let modifiers = keystroke.modifiers;
    if modifiers.function {
        return None;
    }
    let key = NAMES
        .iter()
        .find(|(gpui, _)| *gpui == keystroke.key)
        .map_or(keystroke.key.as_str(), |(_, file)| file);
    let is_mac = cfg!(target_os = "macos");
    let (main, control, meta) = if is_mac {
        (modifiers.platform, modifiers.control, false)
    } else {
        (modifiers.control, false, modifiers.platform)
    };
    let mut shortcut = Shortcut::new(key)?;
    shortcut.main = main;
    shortcut.control = control;
    shortcut.meta = meta;
    shortcut.shift = modifiers.shift || is_shifted(key);
    shortcut.alt = modifiers.alt;
    Some(shortcut)
}

/// The keys as GPUI writes them.
fn keystroke(shortcut: &Shortcut) -> String {
    let key = shortcut.key();
    let shifted = key.to_uppercase();
    let has_own_character = is_shifted(&shifted);
    let key = NAMES.iter().find(|(_, file)| *file == key).map_or(
        if shortcut.shift && has_own_character {
            &shifted
        } else {
            key
        },
        |(gpui, _)| gpui,
    );
    let modifiers = [
        (shortcut.main, "secondary-"),
        (shortcut.control, "ctrl-"),
        (shortcut.meta, "cmd-"),
        (shortcut.alt, "alt-"),
        (shortcut.shift && !has_own_character, "shift-"),
    ];
    let held = modifiers.iter().filter(|(is_held, _)| *is_held);
    held.map(|(_, name)| *name).chain([key]).collect()
}

/// Whether GPUI reports this character instead of the key with Shift. It does for every key except
/// the letters from A to Z.
fn is_shifted(key: &str) -> bool {
    let mut characters = key.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        return false;
    };
    let is_letter = character.is_alphabetic();
    if is_letter {
        !character.is_ascii() && !character.is_lowercase()
    } else {
        !WITHOUT_SHIFT.contains(character)
    }
}
