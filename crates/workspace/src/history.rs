use vault::VaultPath;

use crate::{item::Location, pane::TabId, pane_tree::PaneId};

const MOST_PLACES: usize = 100;

/// What was shown, and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub pane: PaneId,
    pub tab: TabId,
    /// With the state that the item had when its tab closed.
    pub location: Location,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Back,
    Forward,
}

/// What a window showed one after the other, as in a browser. It does not repeat the item that shows
/// already, so the same note in another pane is no step.
#[derive(Debug, Default)]
pub(crate) struct History {
    places: Vec<Place>,
    current: usize,
}

impl History {
    /// Adds the item that shows now. What was ahead is gone when it is another one.
    pub fn visit(&mut self, pane: &PaneId, tab: &TabId, location: Location) {
        if let Some(place) = self.places.get_mut(self.current) {
            if place.location.is_same_item(&location) {
                place.pane = pane.clone();
                place.tab = tab.clone();
                return;
            }
            self.places.truncate(self.current + 1);
        }
        self.places.push(Place {
            pane: pane.clone(),
            tab: tab.clone(),
            location,
        });
        if self.places.len() > MOST_PLACES {
            self.places.remove(0);
        }
        self.current = self.places.len() - 1;
    }

    fn neighbor(&self, step: Step) -> Option<usize> {
        let index = match step {
            Step::Back => self.current.checked_sub(1)?,
            Step::Forward => self.current + 1,
        };
        (index < self.places.len()).then_some(index)
    }

    pub fn can_go(&self, step: Step) -> bool {
        self.neighbor(step).is_some()
    }

    pub fn go(&mut self, step: Step) -> Option<Place> {
        self.current = self.neighbor(step)?;
        self.places.get(self.current).cloned()
    }

    /// Keeps the state of an item whose tab closes, for when it opens again.
    pub fn leave(&mut self, location: &Location) {
        for place in &mut self.places {
            if place.location.is_same_item(location) {
                place.location.state = location.state.clone();
            }
        }
    }

    pub fn follow_move(&mut self, moved: impl Fn(&VaultPath) -> Option<VaultPath>) {
        for place in &mut self.places {
            let path = &mut place.location.path;
            if let Some(moved) = path.as_ref().and_then(&moved) {
                *path = Some(moved);
            }
        }
    }

    /// Forgets the items whose file is gone.
    pub fn retain(&mut self, exists: impl Fn(&VaultPath) -> bool) {
        let mut kept: Vec<Place> = Vec::with_capacity(self.places.len());
        let mut current = 0;
        for (index, place) in std::mem::take(&mut self.places).into_iter().enumerate() {
            let location = &place.location;
            let last = kept.last();
            let is_repeated = last.is_some_and(|last| last.location.is_same_item(location));
            if location.path.as_ref().is_none_or(&exists) && !is_repeated {
                kept.push(place);
            }
            if index <= self.current {
                current = kept.len().saturating_sub(1);
            }
        }
        self.places = kept;
        self.current = current;
    }
}
