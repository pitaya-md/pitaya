/// What of Notion does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finding {
    /// The table of a database stayed a table, because the archive has not all of its rows.
    Database,
    /// Some rows of a database have no page, so its CSV file came too.
    RowsWithoutPage,
    /// Relations are links to notes.
    Relation,
    /// Formulas and rollups are the value that they had.
    Computed,
    /// Currencies and percent signs are not a part of a number.
    Unit,
    /// A date with an hour or an end has the whole value in a second property.
    WholeDate,
    /// The values of a property do not all have its type, so they are text.
    UnreadColumn,
    /// A type of property that this crate does not know.
    UnknownProperty,
    /// The color of a text is gone. One behind a text became a highlight.
    TextColor,
    /// A page names a file that is not in the archive, or that Notion did not give.
    MissingFile,
    /// Links to pages that were not imported still lead to Notion.
    LinkToNotion,
    /// Notion did not calculate a formula or a rollup, because it needs too much.
    NotComputed,
    /// An icon that is not an emoji.
    Icon,
    /// A block that has no text, such as a button.
    Block,
    /// Views, filters and sorting that are not the same here. The report names them.
    View,
}
