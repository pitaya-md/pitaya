use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

/// Replaces a file that the app keeps outside of a vault, in one step. The new content is on the
/// disk before it takes the name, so a power loss leaves the old file or the new one. Blocks, so
/// call it from a background task.
pub fn write_app_file(location: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = location.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut staged = location.as_os_str().to_owned();
    staged.push(".new");
    let mut file = File::create(&staged)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(staged, location)
}
