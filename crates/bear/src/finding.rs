use language::{Text, tr};

/// What of Bear does not work in Pitaya, or not in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// A note in the trash.
    Trashed,
    Archived,
    Pinned,
    Tag,
    /// A link to a note that the backup does not have.
    LostLink,
    /// A file that the backup does not have.
    MissingFile,
}

impl Finding {
    /// One line for the person who imports.
    pub fn text(self) -> Text {
        match self {
            Self::Trashed => tr!("Notes in the trash, which stayed in Bear"),
            Self::Archived => tr!("Archived notes, which came into the folder “Archive”"),
            Self::Pinned => tr!("Pinned notes, which are not pinned here"),
            Self::Tag => tr!(
                "Notes with tags that changed, because a tag here has no spaces or \
                              signs"
            ),
            Self::LostLink => tr!("Notes with links to notes that the backup does not have"),
            Self::MissingFile => tr!("Notes that show a file which the backup does not have"),
        }
    }
}
