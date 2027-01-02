//! What plugins change in a note that leaves the app, as a file or as a page on the web.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use export::Replacement;
use gpui::{App, Entity, Task};
use markdown::Document;
use theme::CalloutTypes;
use workspace::OpenVault;

use crate::{callouts::exported_callouts, plugins::Plugins, texts::shown_texts};

/// How often it looks whether plugins are still starting, and how many times at most. A plugin that
/// waits for something as it starts has no limit of its own.
const STARTING: Duration = Duration::from_millis(100);
const MOST_LOOKS: usize = 100;

/// What the running plugins of a vault add to a page, in the light look of the app.
#[derive(Default)]
pub struct Exported {
    pub replacements: Vec<Replacement>,
    pub callouts: CalloutTypes,
}

/// The languages of the code blocks that plugins can draw in a note.
pub fn code_languages(text: &str) -> BTreeSet<String> {
    let document = match Document::parse(text) {
        Ok(document) => document,
        Err(error) => {
            log::warn!("a note cannot be parsed: {error}");
            return BTreeSet::new();
        }
    };
    plugin_notes::blocks(&document, text)
        .filter_map(|block| block.language().map(str::to_owned))
        .collect()
}

/// Waits for the plugins that are starting, and goes on without them after ten seconds.
pub fn exported(vault: &Entity<OpenVault>, note: Arc<str>, cx: &mut App) -> Task<Exported> {
    let plugins = Plugins::of(vault, cx);
    let vault = vault.clone();
    cx.spawn(async move |cx| {
        for _ in 0..MOST_LOOKS {
            if !plugins.read_with(cx, |plugins, _| plugins.are_starting()) {
                break;
            }
            cx.background_executor().timer(STARTING).await;
        }
        let texts = cx.update(|cx| shown_texts(&vault, note, cx)).await;
        let replacements = texts.into_iter().map(|(range, part)| Replacement {
            range,
            shown: part.into(),
        });
        Exported {
            replacements: replacements.collect(),
            callouts: cx.update(|cx| exported_callouts(&vault, cx)),
        }
    })
}
