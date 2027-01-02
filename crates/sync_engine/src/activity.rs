use language::{Text, tr};
use std::{fmt, time::SystemTime};

/// One line of the log that a person can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub at: SystemTime,
    pub kind: ActivityKind,
    /// The file, or empty when it is about the whole vault.
    pub path: String,
    /// Another path or the reason, when there is one.
    pub detail: String,
}

macro_rules! kinds {
    ($($kind:ident $name:literal $sentence:expr,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ActivityKind {
            $($kind,)*
        }

        impl ActivityKind {
            pub(crate) const ALL: &[Self] = &[$(Self::$kind,)*];

            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name,)*
                }
            }

            pub(crate) fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$kind),)*
                    _ => None,
                }
            }

            fn sentence(self) -> Text {
                match self {
                    $(Self::$kind => $sentence,)*
                }
            }
        }
    };
}

impl ActivityKind {
    /// Whether a person may want to know about it without looking for it.
    pub fn is_problem(self) -> bool {
        match self {
            Self::Conflicted
            | Self::KeptBoth
            | Self::KeptVersion
            | Self::Restored
            | Self::Replaced
            | Self::Lost
            | Self::LeftOpen
            | Self::ClosedTrade
            | Self::Waiting
            | Self::Interrupted
            | Self::ServerWentBack => true,
            Self::Uploaded
            | Self::Downloaded
            | Self::Merged
            | Self::Resolved
            | Self::TrashedHere
            | Self::DeletedThere
            | Self::Erased
            | Self::Closed
            | Self::RenamedHere
            | Self::RenamedThere
            | Self::Finished => false,
        }
    }
}

kinds! {
    Uploaded "uploaded" tr!("Uploaded"),
    Downloaded "downloaded" tr!("Downloaded"),
    Merged "merged" tr!("Combined the changes from here and from another device in"),
    Conflicted "conflicted" tr!("Needs a decision, because it changed here and on another device:"),
    Resolved "resolved" tr!("Resolved the conflict in"),
    KeptBoth "kept-both" tr!("Kept both versions of"),
    KeptVersion "kept-version" tr!("Kept the text from another device in the history of"),
    TrashedHere "trashed-here" tr!("Moved to the trash, because it was deleted on another device:"),
    DeletedThere "deleted-there" tr!("Deleted on the server"),
    Erased "erased" tr!("Removed the earlier versions on the server of"),
    Closed "closed" tr!("Kept the earlier versions of a deleted file restricted:"),
    LeftOpen "left-open" tr!("Did not restrict a deleted file again, because another one has its \
                              name now:"),
    ClosedTrade "closed-trade" tr!("Restricted, because it traded names with something \
                                    restricted:"),
    RenamedHere "renamed-here" tr!("Renamed like on another device:"),
    RenamedThere "renamed-there" tr!("Renamed on the server"),
    Restored "restored" tr!("Undid a change to a file you may only read, and kept your text \
                             among the recovered ones:"),
    Replaced "replaced" tr!("Took the version from another device, and kept yours among the \
                             recovered ones:"),
    Lost "lost" tr!("Moved to the trash of this computer, because you can no longer open it:"),
    Waiting "waiting" tr!("Cannot sync yet:"),
    Interrupted "interrupted" tr!("Sync was interrupted"),
    ServerWentBack "server-went-back" tr!("The server went back to an earlier copy, so \
                                           everything was compared again. Notes deleted since \
                                           then can be back"),
    Finished "finished" tr!("Up to date with the server"),
}

impl fmt::Display for Activity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind.sentence().as_str())?;
        if !self.path.is_empty() {
            write!(formatter, " {}", self.path)?;
        }
        if !self.detail.is_empty() {
            write!(formatter, " ({})", self.detail)?;
        }
        Ok(())
    }
}
