use std::sync::Arc;

use vault::VaultPath;

use super::Sureness;
use crate::MemoryNote;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Upkeep {
    /// The surest first.
    pub duplicates: Vec<Duplicate>,
    pub still_linked: Vec<StillLinked>,
    /// Active memories that nobody changed for long, oldest first.
    pub old: Vec<(VaultPath, Arc<MemoryNote>)>,
}

/// Two active memories that likely say the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Duplicate {
    pub older: VaultPath,
    pub newer: VaultPath,
    pub sureness: Sureness,
    pub likeness: f32,
}

/// A superseded memory and the notes that still link to it, other than the one that replaced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillLinked {
    pub path: VaultPath,
    pub linked_from: Vec<VaultPath>,
}
