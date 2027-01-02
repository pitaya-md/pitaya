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
    ($($kind:ident $name:literal $sentence:literal,)*) => {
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

            fn sentence(self) -> &'static str {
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
    Uploaded "uploaded" "Uploaded",
    Downloaded "downloaded" "Downloaded",
    Merged "merged" "Combined the changes from here and from another device in",
    Conflicted "conflicted" "Needs a decision, because it changed here and on another device:",
    Resolved "resolved" "Resolved the conflict in",
    KeptBoth "kept-both" "Kept both versions of",
    KeptVersion "kept-version" "Kept the text from another device in the history of",
    TrashedHere "trashed-here" "Moved to the trash, because it was deleted on another device:",
    DeletedThere "deleted-there" "Deleted on the server",
    Erased "erased" "Removed the earlier versions on the server of",
    Closed "closed" "Kept the earlier versions of a deleted file restricted:",
    LeftOpen "left-open" "Did not restrict a deleted file again, because another one has its name now:",
    ClosedTrade "closed-trade" "Restricted, because it traded names with something restricted:",
    RenamedHere "renamed-here" "Renamed like on another device:",
    RenamedThere "renamed-there" "Renamed on the server",
    Restored "restored" "Undid a change to a file you may only read, and kept your text among the recovered ones:",
    Replaced "replaced" "Took the version from another device, and kept yours among the recovered ones:",
    Lost "lost" "Moved to the trash of this computer, because you can no longer open it:",
    Waiting "waiting" "Cannot sync yet:",
    Interrupted "interrupted" "Sync was interrupted",
    ServerWentBack "server-went-back" "The server went back to an earlier copy, so everything was compared again. Notes deleted since then can be back",
    Finished "finished" "Up to date with the server",
}

impl fmt::Display for Activity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind.sentence())?;
        if !self.path.is_empty() {
            write!(formatter, " {}", self.path)?;
        }
        if !self.detail.is_empty() {
            write!(formatter, " ({})", self.detail)?;
        }
        Ok(())
    }
}
