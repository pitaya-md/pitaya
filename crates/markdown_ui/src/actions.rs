use gpui::{Action, App, KeyBinding, OperatingSystem, actions};

/// Where the keys of [`bind_default_keys`] work: in an editor with several lines.
const KEY_CONTEXT: &str = "Editor && !SingleLine";

/// Around a note's text and the bars that belong to it.
pub(crate) const NOTE_KEY_CONTEXT: &str = "NoteEditor";
pub(crate) const FIND_BAR_KEY_CONTEXT: &str = "FindBar";

actions!(
    markdown,
    [
        /// Moves the selected items out of the list they are nested in.
        Outdent,
        /// Starts a line that belongs to the same item or quote.
        InsertLineBreak,
        ToggleStrong,
        ToggleEmphasis,
        ToggleStrikethrough,
        ToggleHighlight,
        ToggleCode,
        ToggleLink,
        /// Makes tasks out of the selected lines, or items without a check box.
        ToggleTask,
        /// Checks the selected tasks or opens them again.
        ToggleTaskDone,
        ToggleHeading1,
        ToggleHeading2,
        ToggleHeading3,
        ToggleHeading4,
        ToggleHeading5,
        ToggleHeading6,
        ToggleBulletedList,
        ToggleNumberedList,
        ToggleQuote,
        /// Takes headings, items and quotes back to plain text.
        TurnIntoText,
        /// Makes the selected text a formula.
        ToggleMath,
        InsertCodeBlock,
        InsertMathBlock,
        InsertCallout,
        InsertTable,
        InsertImage,
        // What these change is the table with the caret.
        AddTableRowAbove,
        AddTableRowBelow,
        AddTableRowAtEnd,
        AddTableColumnLeft,
        AddTableColumnRight,
        AddTableColumnAtEnd,
        DuplicateTableRow,
        DuplicateTableColumn,
        MoveTableRowUp,
        MoveTableRowDown,
        MoveTableColumnLeft,
        MoveTableColumnRight,
        AlignTableColumnLeft,
        AlignTableColumnCenter,
        AlignTableColumnRight,
        ClearTableCell,
        DeleteTableRow,
        DeleteTableColumn,
        DeleteTable,
        CopyTableAsMarkdown,
        CopyTable,
        CopyTableRow,
        CopyTableColumn,
        /// Folds the line with the caret, or what it is in, or opens it again.
        ToggleFold,
        Unfold,
        FoldAll,
        UnfoldAll,
        /// Shows the note for reading, or for writing again.
        ToggleReading,
        ToggleSource,
        /// Opens the bar that finds text in the note.
        Find,
        /// Opens the bar with a field for what replaces the matches.
        FindAndReplace,
        FindNext,
        FindPrevious,
        CloseFindBar,
        /// Searches for the selected text, here and in every app that shares the system's search.
        UseSelectionForFind,
        /// In a field for messages, where enter sends the text.
        StartNewLine,
    ]
);

/// Inserts a callout of the type with this name.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = markdown, no_json)]
pub struct InsertCalloutOf(pub &'static str);

/// Binds the keys that only work in the bars over a note and in fields for messages. An app that binds the actions of this
/// crate itself needs these too, after the keys of the editor.
pub fn bind_bar_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("shift-enter", FindPrevious, Some("FindBar > Editor")),
        KeyBinding::new("escape", CloseFindBar, Some("FindBar > Editor")),
        KeyBinding::new("escape", CloseFindBar, Some(FIND_BAR_KEY_CONTEXT)),
        KeyBinding::new("shift-enter", StartNewLine, Some("MessageField > Editor")),
    ]);
}

/// Binds keys for the actions of this crate. They have to be bound after those of the editor,
/// which binds shift-enter too.
pub fn bind_default_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("shift-tab", Outdent, context),
        KeyBinding::new("shift-enter", InsertLineBreak, context),
    ]);
    bind_bar_keys(cx);
    let is_apple = matches!(
        cx.platform_info().os,
        OperatingSystem::Mac | OperatingSystem::Ios
    );
    macro_rules! bind_with_command {
        ($context:expr; $($keys:literal => $action:ident,)*) => {{
            let context = Some($context);
            if is_apple {
                cx.bind_keys([$(KeyBinding::new(concat!("cmd-", $keys), $action, context),)*]);
            } else {
                cx.bind_keys([$(KeyBinding::new(concat!("ctrl-", $keys), $action, context),)*]);
            }
        }};
    }
    bind_with_command! {
        NOTE_KEY_CONTEXT;
        "f" => Find,
        "alt-f" => FindAndReplace,
        "g" => FindNext,
        "shift-g" => FindPrevious,
        "alt-e" => UseSelectionForFind,
        "e" => ToggleReading,
    }
    bind_with_command! {
        KEY_CONTEXT;
        "b" => ToggleStrong,
        "i" => ToggleEmphasis,
        "shift-x" => ToggleStrikethrough,
        "shift-h" => ToggleHighlight,
        "shift-c" => ToggleCode,
        "shift-k" => ToggleLink,
        "shift-l" => ToggleTask,
        "l" => ToggleTaskDone,
        "alt-1" => ToggleHeading1,
        "alt-2" => ToggleHeading2,
        "alt-3" => ToggleHeading3,
        "alt-4" => ToggleHeading4,
        "alt-5" => ToggleHeading5,
        "alt-6" => ToggleHeading6,
        "alt-[" => ToggleFold,
        "alt-]" => Unfold,
    }
}
