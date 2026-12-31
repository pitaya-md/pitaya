use std::{ops::Deref, slice, sync::Arc};

use crate::snapshot::FileId;

/// The files under one key. Most keys have one file, which then needs no memory of its own, and a
/// clone of many files shares them.
#[derive(Clone, Debug, Default)]
pub(crate) enum FileIds {
    #[default]
    None,
    One(FileId),
    Many(Arc<Vec<FileId>>),
}

impl Deref for FileIds {
    type Target = [FileId];

    fn deref(&self) -> &[FileId] {
        match self {
            Self::None => &[],
            Self::One(id) => slice::from_ref(id),
            Self::Many(ids) => ids,
        }
    }
}

impl FileIds {
    pub fn insert(&mut self, position: usize, id: FileId) {
        match self {
            Self::None => *self = Self::One(id),
            Self::One(other) => {
                let mut ids = vec![*other];
                ids.insert(position, id);
                *self = Self::Many(Arc::new(ids));
            }
            Self::Many(ids) => Arc::make_mut(ids).insert(position, id),
        }
    }

    pub fn remove(&mut self, id: FileId) {
        match self {
            Self::None => {}
            Self::One(other) if *other == id => *self = Self::None,
            Self::One(_) => {}
            Self::Many(ids) => Arc::make_mut(ids).retain(|other| *other != id),
        }
    }
}
