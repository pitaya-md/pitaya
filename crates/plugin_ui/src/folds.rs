//! What plugins fold in notes.
//!
//! A plugin gets the whole note, a moment after the last edit, and works on it in short turns on its
//! own thread. The folds of the text before stay until then and move with it.

use std::{ops::Range, time::Duration};

use editor::{Snapshot, Version};
use gpui::{App, AppContext, Context, Entity, Subscription, Task, Window};
use plugin_host::VaultPath;
use plugin_looks::{LONGEST_FOLDED_NOTE, find_folds};
use plugin_vault::plugin_path;
use workspace::ShownNote;

use crate::plugins::Plugins;

/// How long the text has to stay as it is.
const QUIET: Duration = Duration::from_millis(300);

/// What the folds are for.
#[derive(Clone, PartialEq)]
struct Asked {
    text: Version,
    path: Option<VaultPath>,
    plugins: Vec<u32>,
}

pub(crate) struct PluginFolds {
    note: ShownNote,
    plugins: Entity<Plugins>,
    asked: Option<Asked>,
    finding: Vec<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl PluginFolds {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        cx.new(|cx| {
            let subscriptions = [
                cx.observe(&note.preview, |this: &mut Self, _, cx| this.follow(cx)),
                cx.observe(&plugins, |this, _, cx| this.follow(cx)),
            ];
            let mut this = Self {
                note,
                plugins,
                asked: None,
                finding: Vec::new(),
                _subscriptions: subscriptions,
            };
            this.follow(cx);
            this
        })
    }

    fn text(&self, cx: &App) -> Snapshot {
        let editor = self.note.preview.read(cx).editor();
        editor.read(cx).snapshot().clone()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let plugins = self.plugins.read(cx).folding();
        if plugins.is_empty() && self.asked.is_none() {
            return;
        }
        let text = self.text(cx);
        let asked = Asked {
            text: text.version(),
            path: plugin_path(self.note.document.read(cx).path()),
            plugins: plugins.iter().map(|(run, _)| *run).collect(),
        };
        if self.asked.as_ref() == Some(&asked) {
            return;
        }
        let before = self.asked.replace(asked.clone());
        for run in before.iter().flat_map(|before| &before.plugins) {
            if !asked.plugins.contains(run) {
                self.show(*run, Vec::new(), cx);
            }
        }
        if plugins.is_empty() {
            self.asked = None;
        }
        self.finding.clear();
        let Some(path) = asked.path.filter(|_| text.len() <= LONGEST_FOLDED_NOTE) else {
            for run in asked.plugins {
                self.show(run, Vec::new(), cx);
            }
            return;
        };
        let is_edited = before.is_some_and(|before| before.text != asked.text);
        for (run, plugin) in plugins {
            let (text, path) = (text.clone(), path.clone());
            let quiet = is_edited.then(|| cx.background_executor().timer(QUIET));
            let found = cx.background_spawn(async move {
                if let Some(quiet) = quiet {
                    quiet.await;
                }
                find_folds(&plugin, &path, &text).await
            });
            self.finding.push(cx.spawn(async move |this, cx| {
                let Some(folds) = found.await else { return };
                this.update(cx, |this, cx| {
                    let asked = this.asked.as_ref().map(|asked| asked.text);
                    if asked == Some(this.text(cx).version()) {
                        this.show(run, folds, cx);
                    }
                })
                .ok();
            }));
        }
    }

    fn show(&self, run: u32, folds: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.note
            .preview
            .update(cx, |preview, cx| preview.set_added_folds(run, folds, cx));
    }
}
