use std::{ops::Range, sync::Arc, time::SystemTime};

use futures::{FutureExt, future::Shared};
use gpui::{AnyElement, App, AppContext, Context, SharedString, Task, WeakEntity, Window};
use language::{Text, tr};
use rustc_hash::{FxHashMap, FxHashSet};
use search::{CancelToken, Candidate, FuzzySet, Snippet};
use settings::Exclusions;
use ui::{Icon, Label, LabelSize, ListRow, Tone};
use vault::{FileName, Vault, VaultPath};

use crate::{
    app_state::SearchOrder,
    note_preview::NotePreview,
    note_view::title,
    open_vault::NoteIcons,
    pane::OpenIn,
    picker::{Picker, PickerDelegate},
    vault_search::find,
    workspace_view::Workspace,
};

pub type QuickSwitcher = Picker<NoteDelegate>;

const MOST_MATCHES: usize = 100;
/// How many names come before what is found in the text.
const MOST_NAMES: usize = 20;
const MOST_TEXTS: usize = 20;
/// Shorter queries are in the text of nearly every note.
const SHORTEST_TEXT: usize = 3;
/// What a query for the command palette starts with.
const COMMANDS: char = '>';

/// Every note of the vault by its path.
pub struct NoteDelegate {
    /// Where the notes are that are in no folder.
    vault_name: SharedString,
    vault: Vault,
    index: search::Snapshot,
    icons: NoteIcons,
    /// When the picker opened.
    now: SystemTime,
    notes: Shared<Task<Arc<Notes>>>,
    workspace: WeakEntity<Workspace>,
    cancel: CancelToken,
    /// Of the row that was selected last. It stays until the next one is read.
    preview: Option<NotePreview>,
    shows_preview: bool,
    reading: Task<()>,
}

struct Notes {
    paths: Vec<VaultPath>,
    changed: Vec<Option<SystemTime>>,
    names: FuzzySet,
    recent: Vec<usize>,
}

pub enum NoteMatch {
    Note {
        path: VaultPath,
        /// Marked ranges of the title.
        title: Vec<Range<usize>>,
        /// Marked ranges of the folder.
        folder: Vec<Range<usize>>,
        changed: Option<SystemTime>,
        /// Set for the first one of a group.
        heading: Option<Text>,
    },
    /// No note has this name yet.
    New(VaultPath),
    /// The query is in the text of the note, and not in its name.
    Text(Box<TextMatch>),
}

/// What the switcher looks through.
pub struct Searched {
    pub files: vault::Snapshot,
    pub exclusions: Exclusions,
    /// The latest first.
    pub recent: Vec<VaultPath>,
    pub vault: Vault,
    pub index: search::Snapshot,
    pub icons: NoteIcons,
}

pub struct TextMatch {
    pub path: VaultPath,
    pub snippet: Snippet,
    pub range: Range<usize>,
}

impl NoteDelegate {
    pub fn new(
        vault_name: SharedString,
        searched: Searched,
        shows_preview: bool,
        workspace: WeakEntity<Workspace>,
        cx: &App,
    ) -> Self {
        let Searched {
            files,
            exclusions,
            recent,
            vault,
            index,
            icons,
        } = searched;
        let notes =
            cx.background_spawn(async move { Arc::new(Notes::new(&files, &exclusions, &recent)) });
        Self {
            vault_name,
            vault,
            index,
            now: SystemTime::now(),
            notes: notes.shared(),
            icons,
            workspace,
            cancel: CancelToken::new(),
            preview: None,
            shows_preview,
            reading: Task::ready(()),
        }
    }
}

impl Notes {
    fn new(files: &vault::Snapshot, exclusions: &Exclusions, recent: &[VaultPath]) -> Self {
        let notes = exclusions
            .visible(files)
            .filter(|entry| entry.path().is_markdown());
        let (paths, changed): (Vec<_>, Vec<_>) = notes
            .map(|entry| {
                let changed = entry.stamp().map(|stamp| stamp.modified);
                (entry.path().clone(), changed)
            })
            .unzip();
        let places: FxHashMap<_, _> = paths.iter().zip(0..).collect();
        // The note that shows is the latest one, and nobody switches to where they are.
        let (current, others) = recent
            .split_first()
            .map_or((None, recent), |(current, others)| (Some(current), others));
        let recent = others.iter().chain(current);
        Self {
            names: paths
                .iter()
                .map(|path| Candidate::path(shown_path(path)))
                .collect(),
            recent: recent
                .filter_map(|path| places.get(path).copied())
                .collect(),
            changed,
            paths,
        }
    }

    fn search(
        &self,
        query: &str,
        in_text: impl FnOnce() -> Vec<TextMatch>,
        cancel: &CancelToken,
    ) -> Vec<NoteMatch> {
        let looks_in_text = query.trim().chars().count() >= SHORTEST_TEXT;
        let most = if looks_in_text {
            MOST_NAMES
        } else {
            MOST_MATCHES
        };
        let found = self.names.search(query, &self.recent, most, cancel);
        let found = found.unwrap_or_default();
        let recent = if query.trim().is_empty() {
            self.recent.len()
        } else {
            0
        };
        let mut matches: Vec<_> = found
            .into_iter()
            .enumerate()
            .map(|(place, found)| {
                let path = &self.paths[found.index];
                let name_start = shown_path(path).rfind('/').map_or(0, |slash| slash + 1);
                let (folder, title) = split_ranges(found.ranges, name_start);
                NoteMatch::Note {
                    path: path.clone(),
                    title,
                    folder,
                    changed: self.changed[found.index],
                    heading: match place {
                        0 if recent > 0 => Some(tr!("Recent")),
                        _ if place == recent && recent > 0 => Some(tr!("Other Notes")),
                        _ => None,
                    },
                }
            })
            .collect();
        if looks_in_text {
            let named: FxHashSet<_> = matches.iter().map(|found| found.path().clone()).collect();
            let found = in_text().into_iter();
            let found = found.filter(|found| !named.contains(&found.path));
            matches.extend(found.map(|found| NoteMatch::Text(Box::new(found))));
        }
        if let Some(path) = new_note(query)
            && !matches.iter().any(|found| found.path() == &path)
        {
            matches.push(NoteMatch::New(path));
        }
        matches
    }
}

/// The first place in the text of each note that has the query there.
fn find_in_text(
    query: &str,
    index: &search::Snapshot,
    vault: &Vault,
    cancel: &CancelToken,
) -> Vec<TextMatch> {
    let notes = find(
        query,
        index,
        vault,
        MOST_TEXTS,
        SearchOrder::BestMatch,
        cancel,
    );
    let found = notes.into_iter().filter_map(|note| {
        let place = note.places.into_iter().next()?;
        Some(TextMatch {
            path: note.path,
            range: place.range?,
            snippet: place.snippet,
        })
    });
    found.collect()
}

fn quiet(text: String) -> Label {
    Label::new(text).size(LabelSize::Small).tone(Tone::Muted)
}

/// How long ago something was, such as `3h`.
fn age(time: SystemTime, now: SystemTime) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let seconds = now.duration_since(time).unwrap_or_default().as_secs();
    match seconds {
        ..MINUTE => tr!("now").to_string(),
        MINUTE..HOUR => tr!("{minutes}m", minutes = seconds / MINUTE),
        HOUR..DAY => format!("{}h", seconds / HOUR),
        _ if seconds < 30 * DAY => format!("{}d", seconds / DAY),
        _ if seconds < 365 * DAY => tr!("{months}mo", months = seconds / (30 * DAY)),
        _ => tr!("{years}y", years = seconds / (365 * DAY)),
    }
}

/// The path as the user reads it, without the extension of a note.
fn shown_path(path: &VaultPath) -> &str {
    let hidden = path.name().len() - title(path).len();
    &path.as_str()[..path.as_str().len() - hidden]
}

fn split_ranges(
    ranges: Vec<Range<usize>>,
    name_start: usize,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let folder_end = name_start.saturating_sub(1);
    let folder = ranges
        .iter()
        .map(|range| range.start.min(folder_end)..range.end.min(folder_end));
    let title = ranges
        .iter()
        .map(|range| range.start.saturating_sub(name_start)..range.end.saturating_sub(name_start));
    let is_marked = |range: &Range<usize>| !range.is_empty();
    (
        folder.filter(is_marked).collect(),
        title.filter(is_marked).collect(),
    )
}

/// The note that a query names, when that is a name a note can have.
fn new_note(query: &str) -> Option<VaultPath> {
    let query = query.trim().trim_matches('/');
    let mut path = VaultPath::root();
    let (folders, name) = query.rsplit_once('/').unwrap_or(("", query));
    if name.is_empty() {
        return None;
    }
    for folder in folders.split('/').filter(|folder| !folder.is_empty()) {
        path = path.join(&FileName::parse(folder.trim()).ok()?);
    }
    Some(path.join(&FileName::parse(&format!("{}.md", name.trim())).ok()?))
}

impl NoteDelegate {
    pub fn note_preview(&self) -> Option<&NotePreview> {
        self.preview.as_ref()
    }
}

impl NoteMatch {
    pub fn path(&self) -> &VaultPath {
        match self {
            Self::Note { path, .. } | Self::New(path) => path,
            Self::Text(found) => &found.path,
        }
    }
}

impl PickerDelegate for NoteDelegate {
    type Match = NoteMatch;

    fn placeholder(&self) -> SharedString {
        tr!("Find a note, or type > for commands").into()
    }

    fn verb(&self) -> SharedString {
        tr!("Open").into()
    }

    fn verb_aside(&self) -> Option<SharedString> {
        Some(tr!("Open to the Side").into())
    }

    fn verb_new(&self) -> Option<SharedString> {
        Some(tr!("New Note").into())
    }

    fn heading(&self, found: &NoteMatch) -> Option<SharedString> {
        match found {
            NoteMatch::Note { heading, .. } => heading.map(Into::into),
            NoteMatch::New(_) | NoteMatch::Text(_) => None,
        }
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("There are no notes yet. Type a name to make one").into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<NoteMatch>> {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        let cancel = self.cancel.clone();
        let notes = self.notes.clone();
        let (vault, index) = (self.vault.clone(), self.index.clone());
        cx.background_spawn(async move {
            let notes = notes.await;
            let in_text = || find_in_text(&query, &index, &vault, &cancel);
            notes.search(&query, in_text, &cancel)
        })
    }

    fn row(&self, index: usize, found: &NoteMatch) -> ListRow {
        let path = found.path();
        let folder = match path.parent().filter(|folder| !folder.is_root()) {
            Some(folder) => folder.as_str().to_owned().into(),
            None => self.vault_name.clone(),
        };
        let row = match found {
            NoteMatch::Note {
                title: marked,
                folder: marked_folder,
                changed,
                ..
            } => ListRow::new(index, title(path).to_owned())
                .highlights(marked.clone())
                .detail(folder, marked_folder.clone())
                .end(quiet(
                    changed.map(|time| age(time, self.now)).unwrap_or_default(),
                )),
            NoteMatch::Text(found) => ListRow::new(index, title(path).to_owned())
                .detail(found.snippet.text.clone(), found.snippet.highlights.clone())
                .end(quiet(folder.to_string())),
            NoteMatch::New(_) => ListRow::new(index, tr!("New note “{path}”", path = title(path)))
                .detail(folder, Vec::new()),
        };
        match self.icons.get(path) {
            Some(icon) => row.icon(Icon::emoji(icon.clone())),
            None => row,
        }
    }

    fn choose(&mut self, found: &NoteMatch, window: &mut Window, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| match found {
                NoteMatch::Note { path, .. } => {
                    workspace.open_path(path.clone(), None, window, cx);
                }
                NoteMatch::New(path) => {
                    workspace.create_note(OpenIn::NewTab, path.clone(), window, cx);
                }
                NoteMatch::Text(found) => {
                    workspace.open_path(found.path.clone(), Some(found.range.clone()), window, cx);
                }
            })
            .ok();
    }

    /// Shows the note in a pane of its own.
    fn choose_aside(&mut self, found: &NoteMatch, window: &mut Window, cx: &mut App) {
        if let NoteMatch::New(_) = found {
            return self.choose(found, window, cx);
        }
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.open_to_side(found.path().clone(), window, cx);
            })
            .ok();
    }

    fn shows_preview(&self) -> Option<bool> {
        Some(self.shows_preview)
    }

    fn set_shows_preview(&mut self, shows: bool, cx: &mut App) {
        self.shows_preview = shows;
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.set_shows_note_preview(shows, cx)
            })
            .ok();
    }

    fn selected(&mut self, found: Option<&NoteMatch>, cx: &mut Context<Picker<Self>>) {
        let (path, place) = match found {
            Some(NoteMatch::Note { path, .. }) => (path.clone(), 0),
            Some(NoteMatch::Text(found)) => (found.path.clone(), found.range.start),
            Some(NoteMatch::New(_)) | None => {
                self.reading = Task::ready(());
                self.preview = None;
                return;
            }
        };
        let vault = self.vault.clone();
        let read = cx.background_spawn(async move { NotePreview::read(&vault, path, place) });
        self.reading = cx.spawn(async move |this, cx| {
            let preview = read.await;
            this.update(cx, |this, cx| {
                this.delegate_mut().preview = preview;
                cx.notify();
            })
            .ok();
        });
    }

    fn preview(&self, cx: &App) -> Option<AnyElement> {
        Some(self.preview.as_ref()?.render(cx))
    }

    fn new_row(&self, matches: &[NoteMatch]) -> Option<usize> {
        let is_new = |found: &NoteMatch| matches!(found, NoteMatch::New(_));
        matches.iter().position(is_new)
    }

    fn is_for_another(&self, query: &str) -> bool {
        query.starts_with(COMMANDS)
    }

    fn leave(&mut self, query: String, window: &mut Window, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| {
                let palette = workspace.open_command_palette(window, cx);
                let query = query.trim_start_matches(COMMANDS).trim_start();
                palette.update(cx, |palette, cx| palette.set_query(query, cx));
            })
            .ok();
    }
}
