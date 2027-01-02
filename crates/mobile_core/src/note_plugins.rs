//! Shows in an open note what plugins change of it. A thread asks them, because they can take long.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};

use futures::executor::block_on;
use parking_lot::Mutex;
use plugin_host::TextSurface;
use plugin_looks::{LONGEST_FOLDED_NOTE, Part, Run, Shown, ask, find_folds, shown_in};
use plugin_vault::plugin_path;
use vault::VaultPath;

use crate::{
    CoreError, LiveNoteListener, NotePatch, OpenNote, OpenVault, note_patch::Added,
    open_note::Read, open_vault::parse, vault_plugins::PluginsSlot, vault_sync::spawn,
};

/// How long the text has to stay as it is before plugins read it again.
const QUIET: Duration = Duration::from_millis(300);

type Known = HashMap<Arc<str>, Vec<Shown>>;

/// What the plugins found in the text of one version.
struct Found {
    version: u32,
    added: Vec<(Range<usize>, Added)>,
    folds: Vec<Range<usize>>,
}

/// What plugins show in an open note until it stops.
#[derive(uniffi::Object)]
pub struct NotePlugins {
    note: Arc<OpenNote>,
    found: Arc<Mutex<Option<Found>>>,
    is_open: Arc<AtomicBool>,
    changed: Sender<()>,
}

#[uniffi::export]
impl NotePlugins {
    /// The parts that look different now. It belongs on the thread of the view, after `listener` heard
    /// that there is something.
    pub fn take(&self) -> Vec<NotePatch> {
        let found = self.found.lock().take();
        found.map_or(Vec::new(), |found| {
            let Found {
                version,
                added,
                folds,
            } = found;
            self.note.show_added(version, added, folds)
        })
    }

    pub fn stop(&self) {
        self.is_open.store(false, Ordering::Release);
        self.changed.send(()).ok();
    }
}

#[uniffi::export]
impl OpenVault {
    /// Lets the plugins of the vault change how the note at `path` looks. `listener` hears, from any
    /// thread, that [`NotePlugins::take`] has something.
    pub fn show_plugins(
        self: Arc<Self>,
        path: &str,
        note: Arc<OpenNote>,
        listener: Arc<dyn LiveNoteListener>,
    ) -> Result<Arc<NotePlugins>, CoreError> {
        let path: VaultPath = parse(path)?;
        let (changed, changes) = mpsc::channel();
        note.watch(changed.clone());
        self.plugins.watch(changed.clone());
        let plugins = Arc::new(NotePlugins {
            note: note.clone(),
            found: Arc::default(),
            is_open: Arc::new(AtomicBool::new(true)),
            changed: changed.clone(),
        });
        let (found, is_open) = (plugins.found.clone(), plugins.is_open.clone());
        let vault = Arc::downgrade(&self);
        changed.send(()).ok();
        spawn("plugins in a note", move || {
            let mut reader = Reader::default();
            while changes.recv().is_ok() {
                while reader.has_read && changes.recv_timeout(QUIET).is_ok() {}
                let Some(vault) = vault.upgrade().filter(|_| is_open.load(Ordering::Acquire))
                else {
                    break;
                };
                if let Some(news) = reader.read(&vault.plugins, &path, &note) {
                    *found.lock() = Some(news);
                    listener.wake();
                }
            }
        })?;
        Ok(plugins)
    }
}

/// Remembers what the plugins said, so that they only read what is new to them.
#[derive(Default)]
struct Reader {
    has_read: bool,
    /// By the name of the rules of a plugin.
    known: HashMap<u32, Known>,
    /// Whether the note has something of a plugin.
    shows_any: bool,
}

impl Reader {
    fn read(&mut self, plugins: &PluginsSlot, path: &VaultPath, note: &OpenNote) -> Option<Found> {
        self.has_read = true;
        let (writers, folding) = (plugins.text_writers(), plugins.folding());
        if writers.is_empty() && folding.is_empty() && !self.shows_any {
            return None;
        }
        let Read {
            version,
            front,
            whole,
            texts,
        } = note.read_for_plugins();
        let mut before = std::mem::take(&mut self.known);
        for writer in writers {
            let mut known = before.remove(&writer.rules).unwrap_or_default();
            let texts: HashSet<_> = texts.iter().map(|(text, _)| text.clone()).collect();
            known.retain(|text, _| texts.contains(text));
            let missing = texts.into_iter().filter(|text| !known.contains_key(text));
            let missing: HashSet<_> = missing.collect();
            let rules = writer.rules;
            if !missing.is_empty() {
                known.extend(block_on(ask(writer, missing, TextSurface::LivePreview)));
            }
            self.known.insert(rules, known);
        }
        let added = shown_in(&texts, self.known.values()).into_iter();
        let added = added.map(|(range, part)| (range, part.into()));
        let mut folds = Vec::new();
        if let Some(path) = plugin_path(path)
            && whole.len() <= LONGEST_FOLDED_NOTE
        {
            for plugin in folding {
                folds.extend(block_on(find_folds(&plugin, &path, &whole)).unwrap_or_default());
            }
        }
        folds.retain(|fold: &Range<usize>| front <= fold.start);
        for fold in &mut folds {
            *fold = fold.start - front..fold.end - front;
        }
        let found = Found {
            version,
            added: added.collect(),
            folds,
        };
        self.shows_any = !found.added.is_empty() || !found.folds.is_empty();
        Some(found)
    }
}

impl From<Part> for Added {
    fn from(part: Part) -> Self {
        match part {
            Part::Classes(classes) => Self::Class(classes),
            Part::Runs(runs) => Self::Text(runs.into()),
            Part::Text(text) => {
                let run = Run {
                    text,
                    classes: None,
                    href: None,
                    is_code: false,
                };
                Self::Text([run].into())
            }
        }
    }
}
