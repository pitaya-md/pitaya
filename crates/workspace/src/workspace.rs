//! The windows of the app: panes, tabs, the sidebar, the command palette and open notes.

pub mod actions;
mod app_link;
mod app_state;
mod attachments;
mod card_text;
mod command_palette;
mod commands;
mod document;
mod drop_place;
mod file_menu;
mod file_tree;
mod followed;
mod held_texts;
mod history;
mod item;
mod links;
mod look;
mod material;
mod note_extension;
mod note_header;
mod note_hover;
mod note_icon;
mod note_preview;
mod note_status;
mod note_view;
mod open_vault;
mod outside;
mod outside_view;
mod pane;
mod pane_tree;
mod panel;
mod picker;
mod quick_switcher;
mod recovered_texts;
mod registry;
mod search_index;
mod session;
mod shell;
mod sidebar_link;
mod start_page;
mod status_bar;
mod storage;
mod tab_menu;
mod vault_list;
mod vault_search;
mod vault_switcher;
mod vim_commands;
mod window_layer;
mod workspace_view;

pub use app_link::{AppLink, AppLinkKind, AppLinkKinds, open_app_link};
pub use app_state::{AppState, AppStore, RecentVault, WindowKind, WindowPlace, WindowState};
pub use attachments::{copied_files, destination as link_destination, folder as attachment_folder};
pub use card_text::CardText;
pub use command_palette::{CommandDelegate, CommandPalette};
pub use commands::{Command, Commands, KeyScope, MenuName};
pub use document::{
    Document, DocumentEvent, Flushed, LONGEST_SAVE_DELAY, OutsideDocument, Problem, RETRY_DELAY,
    SAVE_DELAY,
};
pub use drop_place::Edge;
pub use file_menu::{FileMenuExtension, FileMenuExtensions};
pub use file_tree::FileTree;
pub use followed::Followed;
pub use item::{
    ActiveItem, Item, ItemEvent, ItemHandle, ItemKind, ItemKinds, Location, OnItemEvent, OpenItem,
    Reveal,
};
pub use links::{LinkEnd, LinkFinder, find_link};
pub use look::show_start_in;
pub use note_extension::{AttachedExtensions, NoteExtension, NoteExtensions, ShownNote};
pub use note_header::{HeadedNote, NoteHeaderItem, NoteHeaderItems};
pub use note_hover::{HoveredNote, NoteSpot, NoteText};
pub use note_preview::NotePreview;
pub use note_status::NoteStatus;
pub use note_text::FileLink;
pub use note_view::{NoteView, title as note_title};
pub use open_vault::{
    ChangeWait, FolderPage, FolderPages, HeldError, LoadedVault, NoteIcons, OpenVault,
    OpenVaultEvent, OpenedDocument, RunningChange, moved_path,
};
pub use outside::{file_of_address, open_from_outside};
pub use pane::{DraggedTab, OpenIn, Pane, PaneEvent, TabId};
pub use pane_tree::{PaneId, PaneTree, SplitDirection, SplitSide};
pub use panel::{
    OpenPanel, Panel, PanelBadge, PanelEvent, PanelKind, PanelKinds, PanelTarget, Side,
};
pub use picker::{Picker, PickerDelegate};
pub use quick_switcher::{NoteDelegate, NoteMatch, QuickSwitcher, Searched, TextMatch};
pub use registry::{IdTaken, Registered, Registry};
pub use search_index::SearchIndex;
pub use session::{NotePosition, PaneState, Session, SidebarState, TabState, TabType};
pub use shell::{
    Shell, init, is_quitting, open_vault, quit, reopen_windows, restore_windows, show_app,
};
pub use sidebar_link::{SidebarLink, SidebarLinks};
pub use start_page::StartPage;
pub use status_bar::{OpenStatusItem, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace};
pub use tab_menu::{TabMenuExtension, TabMenuExtensions};
pub use vault_search::{FoundNote, FoundPlace, TextDelegate, TextRow, VaultSearch};
pub use window_layer::{WindowLayer, WindowLayers};
pub use workspace_view::{FileMove, FileMover, FileMoves, Workspace};

language::translations!();
