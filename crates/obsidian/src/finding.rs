/// Something of Obsidian that does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    CssSnippet,
    Dataview,
    /// A query that says which folder its notes are in, which is inside another one now.
    DataviewFolder,
    Templater,
    Canvas,
    Excalidraw,
    /// A link that no text could keep right.
    Link,
    Bookmark,
    PropertyType,
    DateFormat,
    AttachmentFolder,
    Hotkey,
    GraphOption,
    /// Excluded files that a regular expression names.
    ExcludedByExpression,
}
