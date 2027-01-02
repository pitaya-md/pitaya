//! What the mobile app calls in Rust. Every function here blocks and belongs off the main thread,
//! which the Expo module `pitaya-core` takes care of. Rules live in the crates that the desktop uses
//! too, so this one only puts them into types that Swift and Kotlin can hold.

mod account;
#[cfg(target_os = "android")]
mod android;
mod drawn_sources;
mod emoji_list;
mod error;
mod known_access;
mod live_note;
mod marketplace;
mod members;
mod note_commands;
mod note_embed;
mod note_export;
mod note_folds;
mod note_icon;
mod note_links;
mod note_look;
mod note_patch;
mod note_plugins;
mod note_suggestions;
mod note_table;
mod old_sync_state;
mod open_note;
mod open_vault;
mod phone_keychain;
mod public_links;
mod reader;
mod recent_notes;
mod server;
mod shared_templates;
mod svg_picture;
#[cfg(test)]
mod test_phone;
mod text_rows;
mod themes;
mod typed_text;
mod vault_arrivals;
mod vault_bookmarks;
mod vault_comments;
mod vault_databases;
mod vault_imports;
mod vault_notes;
mod vault_plugins;
mod vault_properties;
mod vault_search;
mod vault_settings;
mod vault_sync;
mod vault_tag_colors;
mod vault_tasks;
mod vault_templates;

pub use account::{AccountDevice, AccountPlan};
pub use error::{CoreError, Problem};
pub use live_note::{LiveNote, LiveNoteListener, LivePerson, LiveTurn, SavedNote};
pub use marketplace::{
    BlockedItem, InstalledItem, ItemGroup, ItemGroupKind, ItemKind, ItemListing, ItemOrder,
    Marketplace, MarketplaceItem, TakenBack, permission_words,
};
pub use members::{
    InvitePreview, MemberGroup, NotePresence, PendingInvite, VaultMember, VaultPeople,
};
pub use note_embed::{EmbedContent, NoteEmbed, NoteFormula, NoteShape};
pub use note_icon::{IconStep, NoteIcon};
pub use note_links::{LinkEnd, NoteLink};
pub use note_look::{
    CommunityTheme, NoteAddedRun, NoteAddedText, NoteBar, NoteBorder, NoteBox, NoteCalloutTitle,
    NoteCard, NoteCheckbox, NoteCorners, NoteLineButton, NoteLineStyle, NoteLook, NotePage,
    NoteStroke, NoteTableLook, NoteTextStyle,
};
pub use note_patch::{NoteLines, NotePatch, NoteSpan, SpanContent};
pub use note_plugins::NotePlugins;
pub use note_suggestions::{NoteSuggestion, SuggestionChoice, TypedStart};
pub use note_table::{CellAlignment, NoteCell, NoteTable, NoteTableRow, table_columns};
pub use open_note::{NoteEdit, NoteRange, NoteTap, NoteText, NoteUpdate, OpenNote, WritingContext};
pub use open_vault::{ChangeReason, KeptVersion, OpenVault, TextFile, VaultEntry, VaultIdentity};
pub use phone_keychain::{KeychainFailure, PhoneKeychain};
pub use public_links::PublicNote;
pub use recent_notes::{NoteSummary, recent_notes};
pub use server::{Account, InviteRole, Protection, Server, ServerVault, VaultAccess};
pub use shared_templates::{
    NewTemplate, OpenedTemplate, PublicTemplate, SharedTemplate, TemplateAudience, TemplateKind,
};
pub use svg_picture::{SvgPicture, SvgPixels};
pub use text_rows::{changed_words, text_changes};
pub use themes::{ThemeManifest, builtin_themes, community_themes, read_theme_manifest};
pub use typed_text::join_typed_text;
pub use vault_databases::{
    change_database, database_presets, is_database_text, read_database_preset,
};
pub use vault_imports::{
    ImportProgress, inspect_import_file, inspect_import_folder, portable_name, preview_import_file,
};
pub use vault_notes::{Backlink, PropertyUse, TaggedNote, VaultTag};
pub use vault_plugins::PluginListener;
pub use vault_properties::NoteWrite;
pub use vault_search::{FoundNote, Passage, PassagePart};
pub use vault_sync::{
    ConflictTexts, DeletedFile, FileOrigin, KeptSide, LiveRole, SyncListener, SyncedVersion,
};
pub use vault_tag_colors::{TagColor, tag_palette};
pub use vault_tasks::{add_task, answer_reminder, change_task, read_task_form, reminder_actions};
pub use vault_templates::{read_shared_preset, read_team_template, share_preset, template_page};

uniffi::setup_scaffolding!();
