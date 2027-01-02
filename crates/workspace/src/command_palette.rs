use std::{rc::Rc, sync::Arc, time::Duration};

use futures::{
    FutureExt,
    future::{Either, Shared, select},
};
use gpui::{
    Action, App, Context, ParentElement, SharedString, Styled, Task, WeakEntity, Window, div,
};
use language::{Language, Text, tr};
use rustc_hash::FxHashSet;
use search::{CancelToken, Candidate, FuzzyMatch, FuzzySet};
use ui::{IconName, IconTile, KeybindingHint, Label, LabelSize, ListRow, Tone, rems_from_px};

use crate::{
    commands::Commands,
    picker::{Picker, PickerDelegate},
    workspace_view::Workspace,
};

pub type CommandPalette = Picker<CommandDelegate>;

/// The commands that work where the focus was when the palette opened.
pub struct CommandDelegate {
    entries: Rc<[Entry]>,
    names: FuzzySet,
    recent: Vec<usize>,
    /// The ids of the commands that do nothing now, once their owners said so.
    unavailable: Option<Shared<Task<FxHashSet<Arc<str>>>>>,
    workspace: WeakEntity<Workspace>,
}

struct Entry {
    id: Arc<str>,
    label: SharedString,
    /// In English, which guides use, and in lower case.
    english_label: String,
    group: SharedString,
    other_names: &'static [&'static str],
    action: Box<dyn Action>,
    keys: Option<KeybindingHint>,
    icon: IconName,
    tile: IconTile,
}

const RECENT: Text = tr!("Recent");

/// A command that the palette shows.
pub struct CommandMatch {
    command: FuzzyMatch,
    /// Set for the first one of a group.
    heading: Option<SharedString>,
    is_recent: bool,
}

fn in_group(
    heading: SharedString,
    is_recent: bool,
    commands: Vec<FuzzyMatch>,
) -> impl Iterator<Item = CommandMatch> {
    let commands = commands.into_iter().enumerate();
    commands.map(move |(index, command)| CommandMatch {
        command,
        heading: (index == 0).then(|| heading.clone()),
        is_recent,
    })
}

/// How long the palette stays empty at most while plugins say which of their commands apply.
const PATIENCE: Duration = Duration::from_millis(150);

/// The group with the best match comes first, so that match stays the first row.
fn by_group(
    entries: &[Entry],
    found: Vec<FuzzyMatch>,
) -> impl Iterator<Item = CommandMatch> + use<> {
    let mut groups: Vec<(SharedString, Vec<FuzzyMatch>)> = Vec::new();
    for command in found {
        let name = &entries[command.index].group;
        match groups.iter_mut().find(|(group, _)| group == name) {
            Some((_, commands)) => commands.push(command),
            None => groups.push((name.clone(), vec![command])),
        }
    }
    let groups = groups.into_iter();
    groups.flat_map(|(name, commands)| in_group(name, false, commands))
}

/// What stands before a command that has no icon of its own.
fn group_icon(group: &str) -> IconName {
    match group {
        "App" => IconName::Settings,
        "Appearance" => IconName::Palette,
        "Bookmarks" => IconName::Bookmark,
        "Comments" => IconName::Chat,
        "Databases" => IconName::Database,
        "Edit" | "Editor" => IconName::Pencil,
        "File" => IconName::File,
        "Find" => IconName::Search,
        "Format" => IconName::Text,
        "Help" => IconName::CircleHelp,
        "Import and Export" => IconName::ArrowUpRight,
        "Navigate" => IconName::ArrowRight,
        "Properties" => IconName::ListUnordered,
        "Sharing" => IconName::Users,
        "Sync" => IconName::Cloud,
        "Tabs" => IconName::Columns,
        "Tags" => IconName::Tag,
        "Tasks" => IconName::ListChecklist,
        "Templates" => IconName::LayoutTemplate,
        "View" => IconName::Eye,
        _ => IconName::Puzzle,
    }
}

impl CommandDelegate {
    pub(crate) fn new(
        recent: &[Arc<str>],
        not_offered: &FxHashSet<Arc<str>>,
        unavailable: Option<Task<FxHashSet<Arc<str>>>>,
        workspace: WeakEntity<Workspace>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let commands = Commands::all(cx).iter();
        let commands = commands.filter(|command| !not_offered.contains(command.id()));
        let available = commands.filter(|command| window.is_action_available(command.action(), cx));
        let entries: Rc<[Entry]> = available
            .map(|command| Entry {
                id: command.id().clone(),
                label: command.label(),
                english_label: command.english_label().to_lowercase(),
                group: command.group().text(),
                other_names: command.other_names(),
                action: command.action().boxed_clone(),
                keys: KeybindingHint::for_action(command.action(), window, cx),
                icon: command
                    .shown_icon()
                    .unwrap_or_else(|| group_icon(command.group().in_language(Language::English))),
                tile: command.tile(),
            })
            .collect();
        let index_of = |id: &Arc<str>| entries.iter().position(|entry| entry.id == *id);
        Self {
            names: entries
                .iter()
                .map(|entry| Candidate::label(entry.label.to_string()))
                .collect(),
            recent: recent.iter().filter_map(index_of).collect(),
            entries,
            unavailable: unavailable.map(FutureExt::shared),
            workspace,
        }
    }
}

impl PickerDelegate for CommandDelegate {
    type Match = CommandMatch;

    fn placeholder(&self) -> SharedString {
        tr!("What do you want to do?").into()
    }

    fn verb(&self) -> SharedString {
        tr!("Run").into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("No command has this name").into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<CommandMatch>> {
        let found = self.names.search(
            &query,
            &self.recent,
            self.entries.len(),
            &CancelToken::new(),
        );
        let mut found = found.unwrap_or_default();
        let mut recent = Vec::new();
        let words = query.trim().to_lowercase();
        if words.is_empty() {
            let others = found.split_off(self.recent.len().min(found.len()));
            recent = std::mem::replace(&mut found, others);
        }
        let is_found: FxHashSet<_> = found.iter().map(|found| found.index).collect();
        let entries = self.entries.iter().enumerate();
        let others = entries.filter(|(index, entry)| {
            !words.is_empty()
                && !is_found.contains(index)
                && (entry.group.to_lowercase().starts_with(&words)
                    || entry.english_label.contains(&words)
                    || entry
                        .other_names
                        .iter()
                        .any(|name| name.starts_with(&words)))
        });
        found.extend(others.map(|(index, _)| FuzzyMatch {
            index,
            score: 0,
            ranges: Vec::new(),
        }));
        let entries = self.entries.clone();
        let show = move |unavailable: &FxHashSet<Arc<str>>| {
            for list in [&mut recent, &mut found] {
                list.retain(|command| !unavailable.contains(&entries[command.index].id));
            }
            let recent = in_group(RECENT.into(), true, recent);
            recent.chain(by_group(&entries, found)).collect()
        };
        let Some(unavailable) = self.unavailable.clone() else {
            return Task::ready(show(&FxHashSet::default()));
        };
        if let Some(unavailable) = unavailable.peek() {
            return Task::ready(show(unavailable));
        }
        let timeout = cx.background_executor().timer(PATIENCE);
        cx.spawn(async move |_, _| match select(unavailable, timeout).await {
            Either::Left((unavailable, _)) => show(&unavailable),
            Either::Right(_) => show(&FxHashSet::default()),
        })
    }

    fn heading(&self, found: &CommandMatch) -> Option<SharedString> {
        found.heading.clone()
    }

    fn row(&self, index: usize, found: &CommandMatch) -> ListRow {
        let entry = &self.entries[found.command.index];
        let ranges = found.command.ranges.clone();
        let row = ListRow::new(index, entry.label.clone())
            .icon(entry.icon)
            .tile(entry.tile)
            .highlights(ranges);
        let group = found.is_recent.then(|| entry.group.clone());
        row.end(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(rems_from_px(12.))
                .children(
                    group.map(|group| Label::new(group).size(LabelSize::Small).tone(Tone::Muted)),
                )
                .children(entry.keys.clone().map(KeybindingHint::caps)),
        )
    }

    fn choose(&mut self, found: &CommandMatch, window: &mut Window, cx: &mut App) {
        let entry = &self.entries[found.command.index];
        let (id, action) = (entry.id.clone(), entry.action.boxed_clone());
        self.workspace
            .update(cx, |workspace, cx| workspace.remember_command(id, cx))
            .ok();
        window.dispatch_action(action, cx);
    }
}
