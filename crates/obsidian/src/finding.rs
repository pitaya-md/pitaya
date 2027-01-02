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
    pub fn text(self) -> &'static str {
        match self {
            Self::CssSnippet => "CSS snippets do not come along",
            Self::Dataview => "Dataview queries need the Dataview plugin",
            Self::DataviewFolder => {
                "Dataview queries that name a folder find nothing, because it is inside another one now"
            }
            Self::Templater => "Templater commands stay as text",
            Self::Excalidraw => "Excalidraw drawings come along unchanged",
            Self::Link => "Links that could not be kept right",
            Self::Bookmark => "Only notes can have a bookmark",
            Self::PropertyType => "Types of properties without a counterpart",
            Self::DateFormat => "Date formats without a counterpart",
            Self::Hotkey => "Keyboard shortcuts of commands without a counterpart",
            Self::HotkeyKeys => "Keyboard shortcuts with keys that do not work here",
            Self::SecondHotkey => "Commands with more than one shortcut keep the first",
            Self::GraphOption => "Options of the graph without a counterpart",
            Self::ExcludedByExpression => {
                "Files excluded with a regular expression are not excluded here"
            }
            Self::AttachmentFolder => "Attachment folders next to each note are not supported",
        }
    }
}
