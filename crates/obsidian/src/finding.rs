use language::{Text, tr};

/// Something of Obsidian that does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    CssSnippet,
    Dataview,
    /// A query that says which folder its notes are in, which is inside another one now.
    DataviewFolder,
    Templater,
    Excalidraw,
    /// A link that no text could keep right.
    Link,
    Bookmark,
    PropertyType,
    DateFormat,
    AttachmentFolder,
    /// Keys of a command that Pitaya does not have.
    Hotkey,
    /// Keys that only work with the keyboard they were chosen on, or type text here.
    HotkeyKeys,
    /// A command has one shortcut of its own here.
    SecondHotkey,
    GraphOption,
    /// Excluded files that a regular expression names.
    ExcludedByExpression,
}

impl Finding {
    /// One line for the person who imports.
    pub fn text(self) -> Text {
        match self {
            Self::CssSnippet => tr!("CSS snippets do not come along"),
            Self::Dataview => tr!("Dataview queries need the Dataview plugin"),
            Self::DataviewFolder => {
                tr!(
                    "Dataview queries that name a folder find nothing, because it is inside \
                     another one now"
                )
            }
            Self::Templater => tr!("Templater commands stay as text"),
            Self::Excalidraw => tr!("Excalidraw drawings come along unchanged"),
            Self::Link => tr!("Links that could not be kept right"),
            Self::Bookmark => tr!("Only notes can have a bookmark"),
            Self::PropertyType => tr!("Types of properties without a counterpart"),
            Self::DateFormat => tr!("Date formats without a counterpart"),
            Self::Hotkey => tr!("Keyboard shortcuts of commands without a counterpart"),
            Self::HotkeyKeys => tr!("Keyboard shortcuts with keys that do not work here"),
            Self::SecondHotkey => tr!("Commands with more than one shortcut keep the first"),
            Self::GraphOption => tr!("Options of the graph without a counterpart"),
            Self::ExcludedByExpression => {
                tr!("Files excluded with a regular expression are not excluded here")
            }
            Self::AttachmentFolder => tr!("Attachment folders next to each note are not supported"),
        }
    }
}
