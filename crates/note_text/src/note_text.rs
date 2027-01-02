//! What Markdown means while a note is edited: commands, links, the colors of code and the parts of
//! a preview. It knows nothing of the toolkit that shows the note, so that every app follows the
//! same rules.

mod callout;
pub mod code;
pub mod commands;
pub mod conflict;
mod folds;
mod highlight;
mod inline;
mod links;
pub mod pairs;
mod parts;
mod places;
mod text_command;
mod typed;
mod verbatim;

pub use callout::CalloutKind;
pub use folds::{foldable, foldable_at};
pub use highlight::Token;
pub use inline::{ImageReference, InlineElement};
pub use links::{LinkTarget, Subpath, WholeLink, address_scheme, link_at, target_at, target_of};
pub use parts::{CodeLook, Context, Element, LineLook, Part, Place, Reveal, visit_parts};
pub use places::{FileLink, LinkedPlace, find_place, find_section};
pub use text_command::TextCommand;
pub use typed::{OpenWikiLink, Typed};
pub use verbatim::{is_in_code_block, is_verbatim};

language::translations!();
