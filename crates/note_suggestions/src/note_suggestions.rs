//! What the list at the caret suggests while a note is written: links after `[[`, tags after `#`,
//! people after `@` and commands after `/`.

mod found;
mod links;
mod names;

use std::rc::Rc;

use gpui::{App, AppContext, Context, Entity, Task};
use live_index::LiveIndex;
use markdown_ui::{SlashCommands, SuggestionSource, Suggestions, Typed};
use settings::Field;
use settings_ui::provide_fields;
use workspace::{IdTaken, NoteExtension, NoteExtensions, OpenVault, ShownNote};

use crate::{
    links::Links,
    names::{People, Tags},
};

const ID: &str = "suggestions";

/// Adds the suggestions to every note. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    let extension = NoteExtension::new(ID, |note, _, cx| cx.new(|cx| Sources::new(&note, cx)));
    NoteExtensions::add(extension, cx)?;
    provide_fields([Field::SlashCommands], cx);
    Ok(())
}

/// Keeps the sources of a note alive.
struct Sources {
    _sources: [Rc<dyn SuggestionSource>; 4],
}

impl Sources {
    fn new(note: &ShownNote, cx: &mut Context<Self>) -> Self {
        let index = LiveIndex::of(&note.vault, cx);
        let sources: [Rc<dyn SuggestionSource>; 4] = [
            Rc::new(Links::new(note, index.clone())),
            Rc::new(People::new(index.clone(), note.vault.clone())),
            Rc::new(Tags::new(index)),
            Rc::new(Slash {
                vault: note.vault.clone(),
                commands: SlashCommands::default(),
            }),
        ];
        note.writing.update(cx, |writing, cx| {
            for source in &sources {
                writing.add_suggestions(source, cx);
            }
        });
        Self { _sources: sources }
    }
}

/// The commands after `/`, unless the settings turn them off.
struct Slash {
    vault: Entity<OpenVault>,
    commands: SlashCommands,
}

impl SuggestionSource for Slash {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        if !self.vault.read(cx).settings(cx).editor.slash_commands {
            return Task::ready(None);
        }
        self.commands.suggest(typed, cx)
    }
}
