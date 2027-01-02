use std::fs;

use import::file_name;
use vault::FileName;

use crate::{
    CoreError, OpenVault,
    error::{failed, refused},
    open_vault::parse_folder,
};

#[uniffi::export]
impl OpenVault {
    /// Copies the file at `location`, outside of the vault, into `folder`. Nothing that is there
    /// changes: a name that is taken gets a number. Returns the path of the copy.
    pub fn add_file(&self, folder: &str, name: &str, location: &str) -> Result<String, CoreError> {
        let folder = parse_folder(folder)?;
        let bytes = fs::read(location)
            .map_err(|error| refused(&format!("Pitaya could not read {name}: {error}")))?;
        let (stem, ending) = file_name(name);
        let wanted = folder.join(&FileName::parse(&format!("{stem}{ending}")).map_err(failed)?);
        let path = self.vault.snapshot().available_path(&wanted);
        Ok(self.vault.create(&path, bytes)?.path.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_from_outside_never_leaves_the_folder_or_replaces_another() {
        let outside = tempfile::tempdir().unwrap();
        let location = outside.path().join("0");
        fs::write(&location, [0, 159, 146]).unwrap();
        let mine = tempfile::tempdir().unwrap();
        fs::create_dir(mine.path().join("In")).unwrap();
        fs::write(mine.path().join("In/Photo.png"), "mine").unwrap();
        let vault = OpenVault::new(mine.path().to_str().unwrap()).unwrap();
        let add = |folder, name| vault.add_file(folder, name, location.to_str().unwrap());

        assert_eq!(add("In", "Photo.png").unwrap(), "In/Photo 2.png");
        assert_eq!(add("", "Trip.md").unwrap(), "Trip.md");
        assert_eq!(add("New", "../../a.png").unwrap(), "New/-..-a.png");
        assert_eq!(
            fs::read(mine.path().join("In/Photo 2.png")).unwrap(),
            [0, 159, 146]
        );
        assert_eq!(fs::read(mine.path().join("In/Photo.png")).unwrap(), b"mine");
    }
}
