//! The tags of the vault in the left sidebar, a page for the notes of each, and what changes the
//! tags of notes.

mod age;
mod rename_tag;
mod tag_dialog;
mod tag_edit;
mod tag_menu;
mod tag_page;
mod tag_picker;
mod tags_panel;
mod vault_tags;

use gpui::App;
use language::tr;
use ui::IconName;
use workspace::{Command, Commands, IdTaken, ItemKinds, MenuName, PanelKinds, actions::ShowPanel};

pub use rename_tag::rename_tag;
pub use tag_dialog::RenameTagDialog;
pub use tag_edit::{InvalidTag, TagName};
pub use tag_menu::search_in_tag;
pub use tag_page::{NoteRow, TagPage, open_tag};
pub use tag_picker::{FoundTag, TagPicker, TagState};
pub use tags_panel::{TagRow, TagsPanel};
pub use vault_tags::{TagRenamed, VaultTags};

language::translations!();

/// Adds the panel, the page and the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    PanelKinds::add(TagsPanel::kind(), cx)?;
    ItemKinds::add(TagPage::kind(), cx)?;
    let show = ShowPanel(TagsPanel::ID.into());
    let commands = [Command::new("view.tags", tr!("Show Tags"), show).menu(MenuName::View, 1)];
    Commands::register(tr!("View"), commands, cx)?;
    let picker = Command::in_workspace("tags.toggle-picker", tr!("Tag Picker"), TagPicker::open)
        .keys("cmd-t")
        .menu(MenuName::Edit, 3)
        .icon(IconName::Tag);
    Commands::register(tr!("Tags"), [picker], cx)
}
