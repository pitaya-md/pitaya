//! What plugins change in how a note looks: other texts in place of some, the looks of classes, types
//! of callouts and what can be folded. It knows no screen, so the desktop and the phone share it.

mod callouts;
mod folds;
mod looks;
mod rewrites;
mod texts;
mod wording;

pub use callouts::{DeclaredCallout, callout_types};
pub use folds::{LONGEST_FOLDED_NOTE, find_folds};
pub use looks::{Classes, Looks, read_styles};
pub use texts::{
    Part, Run, Shown, ShownPart, ShownRun, TextWriter, ask, drawn, shown_in, shown_texts, texts,
};
pub use wording::{shown_name, shown_reason};
