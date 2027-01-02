use language::tr;

/// Something that did not come along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// The path in the other app.
    pub path: String,
    pub reason: LeftOutReason,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LeftOutReason {
    #[error("{}", tr!("it is a link to another place"))]
    Symlink,
    #[error("{}", tr!("its name is not supported"))]
    UnsupportedName,
    #[error("{}", tr!("another file has the same name"))]
    DuplicateName,
    #[error("{}", tr!("it is not a file"))]
    SpecialFile,
    #[error("{}", tr!("it is in iCloud and not on this device"))]
    NotDownloaded,
    #[error("{}", tr!("it could not be read: {error}", error = .0))]
    Unreadable(String),
    #[error("{}", tr!("it could not be written: {error}", error = .0))]
    NotWritten(String),
}
