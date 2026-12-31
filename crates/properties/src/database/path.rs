//! Which notes of a folder are rows. Paths are relative to the vault and use `/`.

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn stem(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    extension.eq_ignore_ascii_case("md").then_some(stem)
}

/// The folder note, which has the settings of the database: `Work/Projects/Projects.md`.
pub fn database_note_path(folder: &str) -> String {
    format!("{folder}/{}.md", split(folder).1)
}

/// The folder of a database whose folder note is `note`.
pub fn database_folder(note: &str) -> &str {
    split(note).0
}

/// Tells whether a note has the name of its folder.
pub fn is_database_note_path(path: &str) -> bool {
    let (folder, name) = split(path);
    !folder.is_empty() && stem(name) == Some(split(folder).1)
}

/// Tells whether a note directly inside `folder` is one of its rows.
pub fn is_row_path(path: &str, folder: &str) -> bool {
    let (parent, name) = split(path);
    parent == folder && stem(name).is_some() && path != database_note_path(folder)
}

pub fn row_title(path: &str) -> &str {
    let name = split(path).1;
    stem(name).unwrap_or(name)
}
