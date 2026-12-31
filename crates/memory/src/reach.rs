use vault::VaultPath;

/// The folders that an agent was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// With the notes outside folders, and with what comes later. What belongs to Pitaya and what is
    /// hidden stays closed.
    All,
    These(Vec<VaultPath>),
}

impl Default for Reach {
    fn default() -> Self {
        Self::These(Vec::new())
    }
}

impl Reach {
    /// Whether it gives nothing.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::These(folders) if folders.is_empty())
    }

    /// The folders by name. All of them have none.
    pub fn named(&self) -> &[VaultPath] {
        match self {
            Self::All => &[],
            Self::These(folders) => folders,
        }
    }

    /// Whether everything in this folder is given.
    pub fn covers(&self, folder: &VaultPath) -> bool {
        match self {
            Self::All => true,
            Self::These(folders) => folders.iter().any(|given| folder.is_within(given)),
        }
    }

    /// Whether some folder in this one is given, but not all of it.
    pub fn is_in_part(&self, folder: &VaultPath) -> bool {
        self.named().iter().any(|given| given.is_within(folder))
    }

    /// Whether it has some of what is in this path.
    pub fn touches(&self, path: &VaultPath) -> bool {
        self.covers(path) || self.is_in_part(path)
    }

    /// The given folder that holds this one, which cannot be taken back alone.
    pub fn holder(&self, folder: &VaultPath) -> Option<&VaultPath> {
        let mut folders = self.named().iter();
        folders.find(|given| *given != folder && folder.is_within(given))
    }

    /// Gives a folder or takes it back. `top` has the folders that are not in another one.
    pub fn toggle(&mut self, folder: &VaultPath, top: &[VaultPath]) {
        match self {
            Self::All => {
                let rest = top.iter().filter(|other| !folder.is_within(other));
                *self = Self::These(rest.cloned().collect());
            }
            Self::These(folders) => {
                let count = folders.len();
                folders.retain(|given| given != folder);
                if folders.len() == count {
                    folders.retain(|given| !given.is_within(folder));
                    folders.push(folder.clone());
                    folders.sort_unstable();
                }
            }
        }
    }
}
