/// What of Notion does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finding {
    /// The table of a database came as text, with its rows as notes.
    Database,
    /// The color of a text is gone. One behind a text became a highlight.
    TextColor,
    /// A page names a file that is not in the archive.
    MissingFile,
}
