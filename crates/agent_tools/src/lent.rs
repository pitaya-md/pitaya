use std::sync::Arc;

use memory::{can_be_given, store::StoreError};
use parking_lot::Mutex;
use vault::VaultPath;

use crate::ToolError;

/// Notes and folders that an agent may read for as long as its toolbox is used. They are in no
/// settings, and the agent cannot suggest changes there. A clone is the same list, so that a person
/// can take something back while the agent works. It counts from the next call on.
///
/// A place is only a path. Whoever sees the vault change has to tell it here, or what later takes the
/// name of a lent note would be lent too.
#[derive(Clone, Default)]
pub struct Lent(Arc<Mutex<Places>>);

#[derive(Default)]
struct Places {
    now: Vec<VaultPath>,
    moves: Vec<(VaultPath, VaultPath)>,
}

impl Lent {
    /// One note and nothing beside it, or what is in one folder. Fails for the vault itself and for
    /// what belongs to Pitaya.
    pub fn add(&self, place: VaultPath) -> Result<(), ToolError> {
        if !can_be_given(&place) {
            return Err(StoreError::InvalidFolder.into());
        }
        let places = &mut self.0.lock().now;
        if !places.contains(&place) {
            places.push(place);
        }
        Ok(())
    }

    pub fn take_back(&self, place: &VaultPath) {
        self.0.lock().now.retain(|lent| lent != place);
    }

    /// The same note or folder has another path now.
    pub fn follow(&self, from: &VaultPath, to: VaultPath) {
        let mut places = self.0.lock();
        let is_new = !places.now.contains(&to) && can_be_given(&to);
        let Some(place) = places.now.iter().position(|place| place == from) else {
            return;
        };
        match is_new {
            true => places.now[place] = to.clone(),
            false => {
                places.now.remove(place);
            }
        }
        places.moves.push((from.clone(), to));
    }

    /// What [`Lent::follow`] was told since the last call.
    pub fn take_moves(&self) -> Vec<(VaultPath, VaultPath)> {
        std::mem::take(&mut self.0.lock().moves)
    }

    pub fn places(&self) -> Vec<VaultPath> {
        self.0.lock().now.clone()
    }
}
