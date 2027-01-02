//! The import from Obsidian. What the other app writes on disk is known only to the crate
//! `obsidian`, and what comes out of it are notes, settings and themes of Pitaya.

mod dialog;
mod plugins;
mod settings;

pub(crate) use dialog::{choose_vault, use_settings};
pub(crate) use settings::ThemeSteps;
