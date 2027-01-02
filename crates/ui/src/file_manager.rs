use language::{Text, tr};

/// The label of what shows a file or a folder in the file manager of the system.
pub const REVEAL_LABEL: Text = if cfg!(target_os = "macos") {
    tr!("Reveal in Finder")
} else if cfg!(windows) {
    tr!("Reveal in File Explorer")
} else {
    tr!("Reveal in File Manager")
};

/// The label of what shows a file that the app has just written.
pub const SHOW_FILE_LABEL: Text = if cfg!(target_os = "macos") {
    tr!("Show in Finder")
} else if cfg!(windows) {
    tr!("Show in File Explorer")
} else {
    tr!("Show in File Manager")
};
