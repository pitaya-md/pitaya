//! What plugins change in a note: other texts in place of some, the looks of classes, types of
//! callouts and of properties, and what can be folded. It knows no screen, so the desktop and the phone share it.

mod callouts;
mod folds;
mod looks;
mod property_types;
mod rewrites;
mod texts;
mod wording;

pub use callouts::{DeclaredCallout, callout_types};
pub use folds::{LONGEST_FOLDED_NOTE, find_folds};
pub use looks::{Classes, Looks, read_styles};
pub use property_types::{DeclaredType, property_types};
pub use texts::{
    Part, Run, Shown, ShownPart, ShownRun, TextWriter, ask, drawn, shown_in, shown_texts, texts,
};
pub use wording::{shown_name, shown_reason};
