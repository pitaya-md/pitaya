//! Changes to Markdown text that keep its structure right.
//!
//! A command takes a [`Note`] and the selections in it. It answers `None` when it has nothing to
//! say about them, so that the key keeps its usual meaning. An answer without changes means that
//! the key was understood and there is nothing to do.

mod insert;
mod lines;
mod links;
mod lists;
mod note;
mod place;
mod styles;
mod tables;
mod turn;

pub use insert::{NewBlock, delete_fence, insert_block, insert_image, open_fence, toggle_math};
pub use lines::complete_task;
pub use lines::{toggle_heading, toggle_task, toggle_task_done};
pub use links::{paste_link, toggle_link};
pub use lists::{indent, insert_line_break, insert_newline, outdent};
pub use note::{CommandError, Edited, Note};
pub use styles::{TextStyle, toggle_style};
pub use tables::fit_cell;
pub use tables::{
    TableCommand, TableCopy, break_line_in_cell, change_table, copy_cells, copy_table,
    delete_selected_parts, edit_table, next_cell, next_row, paste_cells, previous_cell,
};
pub use turn::{ListForm, toggle_list, toggle_quote, turn_into_text};

/// `Ok(None)` leaves the key to its usual meaning.
pub type Answer = Result<Option<Edited>, CommandError>;
