/// What of Logseq does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// A reference to a block that no page has.
    LostBlock,
    /// A query, or another macro that only Logseq runs.
    Macro,
    /// A property of a block that is not the first one.
    BlockProperty,
    /// A state between open and done.
    TaskState,
    /// A date on which the work starts, next to the one on which it is due.
    Scheduled,
    /// The times that someone worked on a task.
    TimeLog,
    Tag,
    /// A file of Org mode.
    Org,
    /// Marks in a PDF, which came as a note.
    Highlights,
    Whiteboard,
}

impl Finding {
    /// One line for the person who imports.
    pub fn text(self) -> &'static str {
        match self {
            Self::LostBlock => "Pages with references to blocks that are not in the graph",
            Self::Macro => "Pages with queries or macros, which stayed as text",
            Self::BlockProperty => "Pages with properties of blocks, which stayed as text",
            Self::TaskState => {
                "Pages with tasks such as DOING, LATER or WAITING, which are open tasks here, and \
                 canceled ones, which are done and crossed out"
            }
            Self::Scheduled => "Pages with tasks that kept the day of their start only as text",
            Self::TimeLog => "Pages that came without the log of the time spent on tasks",
            Self::Tag => "Pages with tags that changed, because a tag here has no spaces or signs",
            Self::Org => "Pages in Org mode, which came as files and not as notes",
            Self::Highlights => "Highlights in PDF files, which came as notes and not in the files",
            Self::Whiteboard => "Whiteboards, which stayed in Logseq",
        }
    }
}
