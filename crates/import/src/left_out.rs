/// Something that did not come along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// The path in the other app.
    pub path: String,
    pub reason: LeftOutReason,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LeftOutReason {
    #[error("it is a link to another place")]
    Symlink,
    #[error("its name is not supported")]
    UnsupportedName,
    #[error("another file has the same name")]
    DuplicateName,
    #[error("it is not a file")]
    SpecialFile,
    #[error("it is in iCloud and not on this device")]
    NotDownloaded,
    #[error("it could not be read: {0}")]
    Unreadable(String),
    #[error("it could not be written: {0}")]
    NotWritten(String),
}
