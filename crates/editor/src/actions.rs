use gpui::{App, KeyBinding, OperatingSystem, actions};

pub const KEY_CONTEXT: &str = "Editor";

/// The context of [`Editor::single_line`](crate::Editor::single_line). Bindings for
/// [`KEY_CONTEXT`] apply to it too, except those that ask for `!SingleLine`.
pub const SINGLE_LINE_KEY_CONTEXT: &str = "Editor SingleLine";

/// The key context of an editor that shows its text for reading.
pub const READING_KEY_CONTEXT: &str = "Editor Reading";

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveWordLeft,
        MoveWordRight,
        MoveToRowLeft,
        MoveToRowRight,
        MoveToRowStart,
        MoveToRowEnd,
        MoveToDocumentStart,
        MoveToDocumentEnd,
        MovePageUp,
        MovePageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectToRowLeft,
        SelectToRowRight,
        SelectToRowStart,
        SelectToRowEnd,
        SelectToDocumentStart,
        SelectToDocumentEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        AddCaretAbove,
        AddCaretBelow,
        KeepPrimarySelection,
        Backspace,
        Delete,
        DeleteToPreviousWordStart,
        DeleteToNextWordEnd,
        DeleteToRowStart,
        DeleteToRowEnd,
        InsertNewline,
        InsertTab,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        /// Pastes the text alone, or the paths of copied files. Nothing makes more of it.
        PasteAsPlainText,
        CopyLine,
        /// Puts a copy of the lines with carets or selected text below them.
        DuplicateLine,
        ShowCharacterPalette,
    ]
);

/// Binds the platform's usual text editing keys in the [`KEY_CONTEXT`] context. Bindings added
/// later take precedence.
pub fn bind_default_keys(cx: &mut App) {
    macro_rules! bind {
        ($($keys:literal => $action:ident,)*) => {
            cx.bind_keys([$(KeyBinding::new($keys, $action, Some(KEY_CONTEXT)),)*])
        };
    }
    bind! {
        "left" => MoveLeft,
        "right" => MoveRight,
        "up" => MoveUp,
        "down" => MoveDown,
        "home" => MoveToRowStart,
        "end" => MoveToRowEnd,
        "pageup" => MovePageUp,
        "pagedown" => MovePageDown,
        "shift-left" => SelectLeft,
        "shift-right" => SelectRight,
        "shift-up" => SelectUp,
        "shift-down" => SelectDown,
        "shift-home" => SelectToRowStart,
        "shift-end" => SelectToRowEnd,
        "shift-pageup" => SelectPageUp,
        "shift-pagedown" => SelectPageDown,
        "escape" => KeepPrimarySelection,
        "backspace" => Backspace,
        "shift-backspace" => Backspace,
        "delete" => Delete,
        "enter" => InsertNewline,
        "shift-enter" => InsertNewline,
        "tab" => InsertTab,
    }
    let reading = Some("Editor && Reading");
    cx.bind_keys([
        KeyBinding::new("space", MovePageDown, reading),
        KeyBinding::new("shift-space", MovePageUp, reading),
    ]);
    if matches!(
        cx.platform_info().os,
        OperatingSystem::Mac | OperatingSystem::Ios
    ) {
        bind! {
            "alt-left" => MoveWordLeft,
            "alt-right" => MoveWordRight,
            "cmd-left" => MoveToRowLeft,
            "cmd-right" => MoveToRowRight,
            "cmd-up" => MoveToDocumentStart,
            "cmd-down" => MoveToDocumentEnd,
            "alt-shift-left" => SelectWordLeft,
            "alt-shift-right" => SelectWordRight,
            "cmd-shift-left" => SelectToRowLeft,
            "cmd-shift-right" => SelectToRowRight,
            "cmd-shift-up" => SelectToDocumentStart,
            "cmd-shift-down" => SelectToDocumentEnd,
            "cmd-a" => SelectAll,
            "cmd-alt-up" => AddCaretAbove,
            "cmd-alt-down" => AddCaretBelow,
            "alt-backspace" => DeleteToPreviousWordStart,
            "alt-delete" => DeleteToNextWordEnd,
            "cmd-backspace" => DeleteToRowStart,
            "cmd-delete" => DeleteToRowEnd,
            "cmd-z" => Undo,
            "cmd-shift-z" => Redo,
            "cmd-x" => Cut,
            "cmd-c" => Copy,
            "cmd-v" => Paste,
            "ctrl-a" => MoveToRowStart,
            "ctrl-e" => MoveToRowEnd,
            "ctrl-b" => MoveLeft,
            "ctrl-f" => MoveRight,
            "ctrl-p" => MoveUp,
            "ctrl-n" => MoveDown,
            "ctrl-h" => Backspace,
            "ctrl-d" => Delete,
            "ctrl-k" => DeleteToRowEnd,
            "ctrl-cmd-space" => ShowCharacterPalette,
        }
    } else {
        bind! {
            "ctrl-left" => MoveWordLeft,
            "ctrl-right" => MoveWordRight,
            "ctrl-home" => MoveToDocumentStart,
            "ctrl-end" => MoveToDocumentEnd,
            "ctrl-shift-left" => SelectWordLeft,
            "ctrl-shift-right" => SelectWordRight,
            "ctrl-shift-home" => SelectToDocumentStart,
            "ctrl-shift-end" => SelectToDocumentEnd,
            "ctrl-a" => SelectAll,
            "ctrl-alt-up" => AddCaretAbove,
            "ctrl-alt-down" => AddCaretBelow,
            "ctrl-backspace" => DeleteToPreviousWordStart,
            "ctrl-delete" => DeleteToNextWordEnd,
            "ctrl-z" => Undo,
            "ctrl-shift-z" => Redo,
            "ctrl-y" => Redo,
            "ctrl-x" => Cut,
            "ctrl-c" => Copy,
            "ctrl-v" => Paste,
        }
    }
}
