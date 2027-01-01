//! What plugins suggest at the caret, in the list of the app.

use std::{ops::Range, rc::Rc, time::Duration};

use editor::Snapshot;
use futures::{FutureExt, pin_mut, select_biased};
use gpui::{App, Entity, Task, Window};
use markdown_ui::{Accept, Suggestion, SuggestionSource, Suggestions, Typed};
use plugin_host::{EditorSuggestions, PluginId};
use plugin_vault::plugin_path;
use workspace::{Document, ShownNote};

use crate::plugins::Plugins;

/// How long the list waits for plugins. Enter can wait for the list, so this has to be short.
const PATIENCE: Duration = Duration::from_millis(300);

pub(crate) struct PluginSuggestions {
    document: Entity<Document>,
    plugins: Entity<Plugins>,
}

impl PluginSuggestions {
    pub(crate) fn new(note: &ShownNote, plugins: Entity<Plugins>) -> Self {
        Self {
            document: note.document.clone(),
            plugins,
        }
    }
}

impl SuggestionSource for PluginSuggestions {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let Some(path) = plugin_path(self.document.read(cx).path()) else {
            return Task::ready(None);
        };
        let plugins = self.plugins.read(cx).suggesting();
        if plugins.is_empty() {
            return Task::ready(None);
        }
        let (all, text) = (self.plugins.clone(), typed.text().clone());
        let patience = cx.background_executor().timer(PATIENCE).fuse();
        cx.spawn(async move |_| {
            let found = async {
                for (id, plugin) in plugins {
                    match plugin.suggest(&path).wait().await {
                        Ok(Some(found)) if !found.items.is_empty() => return Some((id, found)),
                        Ok(_) => {}
                        Err(error) => log::warn!("{id} could not suggest anything: {error}"),
                    }
                }
                None
            }
            .fuse();
            pin_mut!(found, patience);
            select_biased! {
                found = found => found.map(|(id, found)| list(&all, &id, found, &text)),
                () = patience => None,
            }
        })
    }
}

fn list(
    plugins: &Entity<Plugins>,
    id: &PluginId,
    found: EditorSuggestions,
    text: &Snapshot,
) -> Suggestions {
    let items = found.items.into_iter().enumerate().map(|(index, item)| {
        let (plugins, id, text) = (plugins.clone(), id.clone(), text.clone());
        let choose = move |range: Range<usize>, _: &mut Window, cx: &mut App| {
            let range = text.offset_to_utf16(range.start)..text.offset_to_utf16(range.end);
            plugins.update(cx, |plugins, cx| {
                plugins.choose_suggestion(&id, index, range, cx);
            });
        };
        let mut suggestion = Suggestion::new(item.label, Accept::Run(Rc::new(choose)));
        suggestion.detail = (!item.detail.is_empty()).then(|| item.detail.into());
        suggestion
    });
    Suggestions {
        range: text.offset_from_utf16(found.from)..text.offset_from_utf16(found.to),
        items: items.collect(),
        selects_first: true,
    }
}
