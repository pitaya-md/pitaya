use std::{rc::Rc, sync::Arc};

use gpui::{App, BorrowAppContext, Global};

/// Something that features and plugins add to the app under an id of their own.
pub trait Registered: 'static {
    /// The same in every version, because files refer to it.
    fn id(&self) -> &Arc<str>;
}

#[derive(Debug, thiserror::Error)]
#[error("the id {0:?} is taken")]
pub struct IdTaken(pub Arc<str>);

/// Everything of one sort that the app has now, in the order that it came. Entries come and go
/// while the app runs, and what shows them follows with [`App::observe_global`].
pub struct Registry<T>(Vec<Rc<T>>);

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: 'static> Global for Registry<T> {}

impl<T: Registered> Registry<T> {
    pub fn add(entry: T, cx: &mut App) -> Result<(), IdTaken> {
        if Self::get(entry.id(), cx).is_some() {
            return Err(IdTaken(entry.id().clone()));
        }
        cx.update_default_global(|all: &mut Self, _| all.0.push(Rc::new(entry)));
        Ok(())
    }

    /// Takes an entry out, such as one of a plugin that the user turned off.
    pub fn remove(id: &str, cx: &mut App) {
        if Self::get(id, cx).is_some() {
            cx.update_default_global(|all: &mut Self, _| {
                all.0.retain(|entry| **entry.id() != *id);
            });
        }
    }

    pub fn all(cx: &App) -> &[Rc<T>] {
        cx.try_global::<Self>().map_or(&[], |all| &all.0)
    }

    pub fn get<'a>(id: &str, cx: &'a App) -> Option<&'a Rc<T>> {
        Self::all(cx).iter().find(|entry| **entry.id() == *id)
    }
}
