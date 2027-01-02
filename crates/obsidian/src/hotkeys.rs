use import::Findings;
use serde_json::{Map, Value};
use settings::Shortcut;

use crate::Finding;

/// A command of Pitaya and the keys that the person chose for the same one in Obsidian.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    /// The id of the command in Pitaya.
    pub command: &'static str,
    pub keys: Shortcut,
}

/// Commands that do the same in both apps, by their ids in Obsidian.
const COMMANDS: [(&str, &str); 69] = [
    ("app:decrease-font-size", "view.zoom-out"),
    ("app:go-back", "navigate.back"),
    ("app:go-forward", "navigate.forward"),
    ("app:increase-font-size", "view.zoom-in"),
    ("app:open-help", "help.open-docs"),
    ("app:open-settings", "app.settings"),
    ("app:switch-vault", "vault.switch"),
    ("app:toggle-left-sidebar", "view.toggle-sidebar"),
    ("app:toggle-right-sidebar", "view.toggle-right-sidebar"),
    ("backlink:open", "view.backlinks"),
    ("bases:new-file", "database.new"),
    ("bookmarks:bookmark-current-view", "bookmarks.toggle"),
    ("canvas:new-file", "canvas.new"),
    ("command-palette:open", "navigate.command-palette"),
    ("daily-notes", "navigate.daily-note"),
    ("editor:fold-all", "editor.fold-all"),
    ("editor:indent-list", "editor.indent"),
    ("editor:insert-callout", "format.callout"),
    ("editor:insert-codeblock", "format.code-block"),
    ("editor:insert-link", "format.link"),
    ("editor:insert-mathblock", "format.math-block"),
    ("editor:insert-table", "format.table"),
    ("editor:open-search", "editor.find"),
    ("editor:open-search-replace", "editor.find-and-replace"),
    ("editor:save-file", "file.save"),
    ("editor:set-heading-1", "format.heading-1"),
    ("editor:set-heading-2", "format.heading-2"),
    ("editor:set-heading-3", "format.heading-3"),
    ("editor:set-heading-4", "format.heading-4"),
    ("editor:set-heading-5", "format.heading-5"),
    ("editor:set-heading-6", "format.heading-6"),
    ("editor:toggle-blockquote", "format.blockquote"),
    ("editor:toggle-bold", "format.bold"),
    ("editor:toggle-bullet-list", "format.unordered-list"),
    ("editor:toggle-checklist-status", "format.task-list"),
    ("editor:toggle-code", "format.inline-code"),
    ("editor:toggle-fold", "editor.toggle-fold"),
    ("editor:toggle-highlight", "format.highlight"),
    ("editor:toggle-inline-math", "format.inline-math"),
    ("editor:toggle-italics", "format.italic"),
    ("editor:toggle-numbered-list", "format.ordered-list"),
    ("editor:toggle-source", "editor.toggle-source"),
    ("editor:toggle-strikethrough", "format.strikethrough"),
    ("editor:unfold-all", "editor.unfold-all"),
    ("editor:unindent-list", "editor.outdent"),
    ("file-explorer:duplicate-file", "file.duplicate"),
    ("file-explorer:new-file", "file.new"),
    ("file-explorer:new-folder", "file.new-folder"),
    ("file-explorer:open", "view.files"),
    ("global-search:open", "view.search"),
    ("graph:open", "view.graph"),
    ("graph:open-local", "view.local-graph"),
    ("insert-template", "templates.insert"),
    ("markdown:add-metadata-property", "properties.add"),
    ("markdown:toggle-preview", "editor.toggle-mode"),
    ("open-with-default-app:show", "file.reveal"),
    ("outline:open", "view.outline"),
    ("switcher:open", "navigate.quick-finder"),
    ("tag-pane:open", "view.tags"),
    ("workspace:close", "file.close-tab"),
    ("workspace:close-others", "tabs.close-others"),
    ("workspace:edit-file-title", "file-explorer.rename"),
    ("workspace:new-tab", "tabs.new"),
    ("workspace:next-tab", "tabs.next"),
    ("workspace:previous-tab", "tabs.previous"),
    ("workspace:split-horizontal", "tabs.split-down"),
    ("workspace:split-vertical", "file.open-in-right-split"),
    ("workspace:toggle-pin", "tabs.toggle-pin"),
    ("workspace:undo-close-pane", "file.reopen-closed"),
];

/// Reads `hotkeys.json`, which has only what the person changed. A command without keys there lost
/// the ones that Obsidian gave it, which says nothing about Pitaya.
pub(crate) fn hotkeys(
    stored: &Map<String, Value>,
    findings: &mut Findings<Finding>,
) -> Vec<Hotkey> {
    let mut hotkeys = Vec::new();
    for (id, keys) in stored {
        let keys = keys.as_array().map_or(&[][..], Vec::as_slice);
        if keys.is_empty() {
            continue;
        }
        let known = COMMANDS.iter().find(|(theirs, _)| theirs == id);
        let Some((_, command)) = known else {
            findings.add(Finding::Hotkey, id);
            continue;
        };
        let mut shortcuts = keys.iter().filter_map(shortcut);
        let Some(first) = shortcuts.next() else {
            findings.add(Finding::HotkeyKeys, id);
            continue;
        };
        if keys.len() > 1 {
            findings.add(Finding::SecondHotkey, id);
        }
        hotkeys.push(Hotkey {
            command,
            keys: first,
        });
    }
    hotkeys
}

/// `None` for keys that would type text, or mean something else in Pitaya.
fn shortcut(stored: &Value) -> Option<Shortcut> {
    const IS_MAC: bool = cfg!(target_os = "macos");
    let key = match stored.get("key")?.as_str()? {
        " " => "space",
        key => key,
    };
    let mut shortcut = Shortcut::new(key)?;
    for modifier in stored.get("modifiers")?.as_array()? {
        let held = match (modifier.as_str()?, IS_MAC) {
            ("Mod", _) | ("Meta", true) | ("Ctrl", false) => &mut shortcut.main,
            ("Ctrl", true) => &mut shortcut.control,
            ("Meta", false) => &mut shortcut.meta,
            ("Shift", _) => &mut shortcut.shift,
            ("Alt", _) => &mut shortcut.alt,
            _ => return None,
        };
        *held = true;
    }
    // Obsidian names the key, and Pitaya the character that it types with Shift, which depends on
    // the keyboard.
    let mut characters = key.chars();
    let is_sign = matches!(
        (characters.next(), characters.next()),
        (Some(character), None) if !character.is_ascii_alphabetic()
    );
    (!shortcut.types_text() && !(shortcut.shift && is_sign)).then_some(shortcut)
}
