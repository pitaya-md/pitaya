use language::{Text, tr};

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
    pub fn text(self) -> Text {
        match self {
            Self::Encrypted => tr!("Notes with encrypted text, which stays in Evernote"),
            Self::LostLink => {
                tr!(
                    "Notes with links to notes that are not in these files or share their title, \
                     which came as plain text"
                )
            }
            Self::MissingFile => tr!("Notes that show a file which the export does not have"),
            Self::Tag => tr!("Tags that changed, because a tag here has no spaces or signs"),
            Self::Reminder => tr!("Reminders of notes came as a date in the property “reminder”"),
            Self::Repeat => tr!(
                "Notes with tasks that repeat, which came only with their next \
                                 date"
            ),
            Self::Place => tr!("Notes that came without the place where they were made"),
            Self::TextColor => tr!("Notes with colored text, which came without its color"),
        }
    }
}
