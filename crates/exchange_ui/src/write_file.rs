use std::{
    ffi::OsStr,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Writes a file that the user named in a dialog, at once or not at all. Returns where it is.
///
/// The dialog asked before it gave the name of a file that exists. A name without the extension of
/// the format gets it here, and nobody asked about that file, so it is never replaced.
pub(crate) fn write_file(chosen: &Path, extension: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let is_named = chosen
        .extension()
        .is_some_and(|own| own.eq_ignore_ascii_case(OsStr::new(extension)));
    let mut path = chosen.to_owned();
    if !is_named {
        let mut name = chosen.file_name().unwrap_or_default().to_owned();
        name.push(".");
        name.push(extension);
        path.set_file_name(name);
    }
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".export");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut file = builder.tempfile_in(folder)?;
    file.write_all(bytes)?;
    if is_named {
        file.persist(&path)?;
    } else {
        file.persist_noclobber(&path)?;
    }
    Ok(path)
}
