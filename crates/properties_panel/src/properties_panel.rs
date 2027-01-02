//! The properties of a note, in a card above its text in the place of the frontmatter. A note
//! without properties has no card.

mod add_property;
mod card;
mod shown_cards;

use editor::actions::{Redo, Undo};
use gpui::{App, Context, KeyBinding, Window};
use language::tr;
use ui::IconName;
use workspace::{Command, Commands, IdTaken, MenuName, NoteExtension, NoteExtensions, Workspace};

pub use add_property::{AddProperty, FoundProperty};
pub use card::PropertiesCard;
pub use shown_cards::ShownCards;

language::translations!();

/// Adds the card and its commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    property_ui::init(cx);
    let (undo, redo) = if cx.platform_info().is_mac() {
        ("cmd-z", "cmd-shift-z")
    } else {
        ("ctrl-z", "ctrl-shift-z")
    };
    cx.bind_keys([
        KeyBinding::new(undo, Undo, Some(card::KEY_CONTEXT)),
        KeyBinding::new(redo, Redo, Some(card::KEY_CONTEXT)),
    ]);
    NoteExtensions::add(NoteExtension::new("properties", PropertiesCard::attach), cx)?;
    let commands = [
        Command::in_workspace("properties.add", tr!("Add a Property…"), AddProperty::open)
            .keys("cmd-;")
            .menu(MenuName::Edit, 3)
            .icon(IconName::Plus),
        Command::in_workspace("properties.edit", tr!("Edit Properties"), edit)
            .menu(MenuName::Edit, 3)
            .icon(IconName::ListTree),
        Command::in_workspace("properties.toggle", tr!("Show or Hide Properties"), toggle)
            .menu(MenuName::View, 1),
        Command::in_workspace(
            "properties.show-as-text",
            tr!("Show Properties as Text"),
            show_as_text,
        )
        .menu(MenuName::View, 1),
    ];
    Commands::register(tr!("Properties"), commands, cx)
}

fn edit(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    PropertiesCard::enter_active(workspace, None, window, cx);
}

fn toggle(workspace: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(card) = PropertiesCard::active(workspace, cx) {
        card.update(cx, |card, cx| card.toggle(cx));
    }
}

fn show_as_text(workspace: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(card) = PropertiesCard::active(workspace, cx) {
        card.update(cx, |card, cx| card.toggle_source(cx));
    }
}
