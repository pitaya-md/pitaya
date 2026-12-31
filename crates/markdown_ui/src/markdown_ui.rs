//! Turns Markdown into interface: the live preview of the editor and the blocks it is drawn with.

pub mod actions;
mod blocks;
mod callout;
pub mod commands;
mod find_bar;
mod highlight;
mod inline;
mod live_preview;
mod message_field;
mod note_editor;
mod open_link;
mod over_text;
mod pairs;
mod reading_text;
mod selection_bar;
mod slash_commands;
mod style;
mod suggest;
mod suggestion_list;
mod text_menu;
mod verbatim;

pub use actions::{bind_bar_keys, bind_default_keys};
pub use live_preview::{LivePreview, Preview, PreviewContext, PreviewError};
pub use markdown::is_image;
pub use message_field::{MessageField, MessageFieldEvent};
pub use note_editor::{NoteEditor, NoteMode};
pub use open_link::{LinkTarget, OpenLink, Subpath, WholeLink, address_scheme};
pub use reading_text::ReadingText;
pub use slash_commands::{SlashCommand, SlashCommands};
pub use style::MarkdownStyle;
pub use suggest::{Accept, OpenWikiLink, Suggestion, SuggestionSource, Suggestions, Typed};
pub use text_menu::MenuSource;
