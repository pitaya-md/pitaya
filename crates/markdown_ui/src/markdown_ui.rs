//! Turns Markdown into interface: the live preview of the editor and the blocks it is drawn with.

pub mod actions;
mod blocks;
mod find_bar;
mod live_preview;
mod message_field;
mod note_editor;
mod open_link;
mod over_text;
mod reading_text;
mod selection_bar;
mod slash_commands;
mod style;
mod suggest;
mod suggestion_list;
mod text_menu;

pub use actions::{bind_bar_keys, bind_default_keys};
pub use live_preview::{LivePreview, Preview, PreviewContext, PreviewError};
pub use markdown::is_image;
pub use message_field::{MessageField, MessageFieldEvent};
pub use note_editor::{NoteEditor, NoteMode};
pub use note_text::Typed;
pub use note_text::{LinkTarget, Subpath, WholeLink, address_scheme, commands};
pub use open_link::OpenLink;
pub use reading_text::ReadingText;
pub use slash_commands::SlashCommands;
pub use style::MarkdownStyle;
pub use suggest::{Accept, Suggestion, SuggestionSource, Suggestions};
pub use text_menu::MenuSource;

language::translations!();
