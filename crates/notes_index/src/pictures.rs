use percent_encoding::percent_decode_str;
use vault::{Vault, VaultPath};

/// Finds the file of the picture that a destination in a note names: next to the note, from the
/// root of the vault, or the one with the shortest path that ends so.
pub fn find_picture(vault: &Vault, note: &VaultPath, destination: &str) -> Option<VaultPath> {
    let files = vault.snapshot();
    let folder = note.parent().unwrap_or_else(VaultPath::root);
    let decoded = percent_decode_str(destination).decode_utf8_lossy();
    let near = [folder, VaultPath::root()]
        .into_iter()
        .flat_map(|folder| [folder.resolve(destination), folder.resolve(&decoded)])
        .flatten()
        .find(|path| files.contains(path));
    near.or_else(|| {
        let ends = [destination, &*decoded].map(|end| format!("/{end}"));
        let files = files.entries().filter(|entry| !entry.is_folder());
        let paths = files.map(|entry| entry.path());
        let named = paths.filter(|path| ends.iter().any(|end| path.as_str().ends_with(end)));
        named.min_by_key(|path| path.as_str().len()).cloned()
    })
}
