/// What of Evernote does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// Text that only the password of the person opens.
    Encrypted,
    /// A link to a note that is not in the files, or that shares its title with another.
    LostLink,
    /// A note shows a file that the export does not have.
    MissingFile,
    /// A tag has characters that no tag has here.
    Tag,
    Reminder,
    /// A task that comes again.
    Repeat,
    /// Where the person was.
    Place,
    TextColor,
}

impl Finding {
    /// One line for the person who imports.
    pub fn text(self) -> &'static str {
        match self {
            Self::Encrypted => "Notes with encrypted text, which stays in Evernote",
            Self::LostLink => {
                "Notes with links to notes that are not in these files or share their title, which \
                 came as plain text"
            }
            Self::MissingFile => "Notes that show a file which the export does not have",
            Self::Tag => "Tags that changed, because a tag here has no spaces or signs",
            Self::Reminder => "Reminders of notes came as a date in the property “reminder”",
            Self::Repeat => "Notes with tasks that repeat, which came only with their next date",
            Self::Place => "Notes that came without the place where they were made",
            Self::TextColor => "Notes with colored text, which came without its color",
        }
    }
}
