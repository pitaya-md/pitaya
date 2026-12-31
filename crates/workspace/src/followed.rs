use vault::{Change, VaultEvent, VaultPath};

use crate::open_vault::{OpenVaultEvent, moved_path, renamed_to};

/// What became of a note or folder that somebody knows by its path.
pub enum Followed {
    Same,
    At(VaultPath),
    /// Deleted, or somewhere that the app does not know for sure.
    Gone,
}

impl Followed {
    pub fn after(event: &OpenVaultEvent, path: &VaultPath) -> Self {
        match event {
            OpenVaultEvent::Moved { from, to } => {
                moved_path(path, from, to).map_or(Self::Same, Self::At)
            }
            OpenVaultEvent::Vault(event) => match &**event {
                VaultEvent::Changed { changes, .. } => {
                    let removed = changes.iter().find_map(|change| match change {
                        Change::Removed(entry) if entry.path() == path => Some(entry),
                        _ => None,
                    });
                    removed.map_or(Self::Same, |entry| {
                        renamed_to(entry, changes).map_or(Self::Gone, Self::At)
                    })
                }
                _ => Self::Same,
            },
            _ => Self::Same,
        }
    }
}
