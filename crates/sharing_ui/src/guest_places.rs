use std::collections::BTreeSet;

use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Subscription, WeakEntity, Window, div,
};
use language::{Text, tr};
use live_index::LiveIndex;
use settings_ui::SettingsRow;
use sync::Grant;
use sync_ui::{
    ChoiceRow,
    dialog::{note, rows},
    form::{button, field},
};
use ui::{Icon, IconName, TextField, TextFieldEvent, ThemeContext, rems_from_px};
use vault::{Entry, Snapshot, VaultPath};
use workspace::{OpenVault, note_title};

const MOST_FOUND: usize = 5;
/// How many places at the top of the vault show before someone searches.
const MOST_AT_TOP: usize = 50;
/// The server takes 100 grants in one invitation, and each place needs a second one for its
/// comments.
const MOST_PLACES: usize = 50;

/// The notes and folders that an invitation opens.
pub(crate) struct GuestPlaces {
    /// The one that the dialog is about, which nobody takes out. Paths are like the ones of a
    /// [`Grant`]: those of folders end with `/`.
    own: Option<String>,
    vault: WeakEntity<OpenVault>,
    query: Entity<TextField>,
    found: Vec<String>,
    chosen: Vec<String>,
    left_out: BTreeSet<VaultPath>,
    _query_events: Subscription,
    _index_changes: Option<Subscription>,
}

pub(crate) fn path_of(path: &VaultPath, is_folder: bool) -> String {
    format!("{path}{}", if is_folder { "/" } else { "" })
}

/// Whether who may open `place` may open `path` with it.
fn covers(place: &str, path: &str) -> bool {
    place == path || (place.ends_with('/') && path.starts_with(place))
}

/// The places with `query` in their path. Those that have it in their name come first.
fn find(files: &Snapshot, query: &str, is_new: impl Fn(&str) -> bool) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let places = |matches: &dyn Fn(&Entry) -> bool| {
        let found = files.entries().filter(|entry| matches(entry));
        let paths = found.map(|entry| path_of(entry.path(), entry.is_folder()));
        paths
            .filter(|path| is_new(path))
            .take(MOST_FOUND)
            .collect::<Vec<_>>()
    };
    let is_in_name = |entry: &Entry| entry.name().to_lowercase().contains(&query);
    let mut found = places(&is_in_name);
    if found.len() < MOST_FOUND {
        found.extend(places(&|entry| {
            !is_in_name(entry) && entry.path().as_str().to_lowercase().contains(&query)
        }));
        found.truncate(MOST_FOUND);
    }
    found
}

fn label(own: Option<&str>) -> Text {
    match own {
        Some(_) => tr!("More Notes or Folders"),
        None => tr!("Notes and Folders"),
    }
}

/// The places outside of any folder. Folders come first.
fn at_top(files: &Snapshot, is_new: impl Fn(&str) -> bool) -> Vec<String> {
    let entries = files.entries();
    let top = entries.filter(|entry| !entry.path().as_str().contains('/'));
    let (folders, others): (Vec<_>, Vec<_>) = top.partition(|entry| entry.is_folder());
    let top = folders.into_iter().chain(others);
    top.map(|entry| path_of(entry.path(), entry.is_folder()))
        .filter(|path| is_new(path))
        .take(MOST_AT_TOP)
        .collect()
}

impl GuestPlaces {
    pub fn new(
        own: Option<String>,
        vault: WeakEntity<OpenVault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            TextField::new(label(own.as_deref()), window, cx).placeholder(tr!("Search by name"))
        });
        let index = vault.upgrade();
        let index = index.and_then(|vault| LiveIndex::existing(&vault, cx).cloned());
        let mut places = Self {
            own,
            vault,
            found: Vec::new(),
            chosen: Vec::new(),
            left_out: BTreeSet::new(),
            _query_events: cx.subscribe(&query, |this, _, event, cx| match event {
                TextFieldEvent::Changed => this.search(cx),
                TextFieldEvent::Submitted => {
                    if let Some(first) = this.found.first().cloned() {
                        this.add(first, cx);
                    }
                }
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
            query,
            _index_changes: index.map(|index| {
                cx.observe(&index, |this, _, cx| {
                    this.find_left_out(cx);
                    cx.notify();
                })
            }),
        };
        places.find_left_out(cx);
        places.search(cx);
        places
    }

    /// Everything that the invitation opens.
    pub fn paths(&self) -> Vec<String> {
        let is_new = |place: &&String| !self.own.as_ref().is_some_and(|own| covers(place, own));
        let others = self.chosen.iter().filter(is_new);
        self.own.iter().chain(others).cloned().collect()
    }

    /// What the server is asked for: the places, and the comments of each.
    pub fn grants(&self, can_write: bool) -> Vec<Grant> {
        let grants = self.paths().into_iter();
        let grants = grants.map(|path| Grant { path, can_write });
        grants
            .flat_map(|grant| [grant.for_comments(), grant])
            .collect()
    }

    /// What the notes of the invitation show and the invitation does not open.
    pub fn left_out(&self) -> &BTreeSet<VaultPath> {
        &self.left_out
    }

    /// Opens also what the notes show.
    pub fn include_left_out(&mut self, cx: &mut Context<Self>) {
        let room = MOST_PLACES.saturating_sub(self.paths().len());
        let shown: Vec<_> = self.left_out.iter().take(room).collect();
        let shown = shown.into_iter().map(|path| path_of(path, false));
        self.chosen.extend(shown.collect::<Vec<_>>());
        self.find_left_out(cx);
        self.search(cx);
    }

    /// Tells what else a guest needs to see the notes whole.
    pub fn what_guests_see(&self) -> SharedString {
        const REST: Text = tr!("Guests see nothing else of the vault.");
        let mut files = self.left_out.iter();
        match (files.next(), files.len()) {
            (None, _) => REST.into(),
            (Some(file), 0) => {
                let name = file.name();
                tr!("{REST} “{name}”, which a note shows, does not come along unless you add it.")
                    .into()
            }
            (Some(_), more) => {
                let count = more + 1;
                tr!("{REST} {count} files that notes show do not come along unless you add them.")
                    .into()
            }
        }
    }

    fn find_left_out(&mut self, cx: &App) {
        self.left_out = self.look_for_left_out(cx);
    }

    /// Goes through every note of the vault, so call it only after a change.
    fn look_for_left_out(&self, cx: &App) -> BTreeSet<VaultPath> {
        let vault = self.vault.upgrade();
        let index = vault.and_then(|vault| LiveIndex::existing(&vault, cx).cloned());
        let Some(notes) = index.as_ref().and_then(|index| index.read(cx).snapshot()) else {
            return BTreeSet::new();
        };
        let places = self.paths();
        let is_open = |path: &VaultPath| places.iter().any(|place| covers(place, path.as_str()));
        let open = notes.notes().filter(|(path, _)| is_open(path));
        open.flat_map(|(path, note)| {
            let shown = note.links().filter(|link| link.is_embed);
            shown.filter_map(move |link| notes.follow(&link, path))
        })
        .filter(|path| !is_open(path))
        .cloned()
        .collect()
    }

    fn is_full(&self) -> bool {
        self.paths().len() >= MOST_PLACES
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.chosen.clear();
        self.find_left_out(cx);
        self.query.update(cx, |query, cx| query.set_text("", cx));
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text(cx);
        let is_new = |path: &str| {
            let mut places = self.chosen.iter().chain(&self.own);
            !places.any(|place| covers(place, path))
        };
        let vault = self.vault.upgrade().filter(|_| !self.is_full());
        let shows_top = self.own.is_none() && query.trim().is_empty();
        self.found = vault.map_or_else(Vec::new, |vault| match shows_top {
            true => at_top(vault.read(cx).files(), is_new),
            false => find(vault.read(cx).files(), &query, is_new),
        });
        cx.notify();
    }

    fn add(&mut self, path: String, cx: &mut Context<Self>) {
        self.chosen.retain(|place| !covers(&path, place));
        self.chosen.push(path);
        self.find_left_out(cx);
        self.search(cx);
        self.query.update(cx, |query, cx| query.set_text("", cx));
        cx.notify();
    }

    pub fn remove(&mut self, path: &str, cx: &mut Context<Self>) {
        self.chosen.retain(|place| place != path);
        self.find_left_out(cx);
        self.search(cx);
    }

    /// The places to choose from, as a list in a dialog. The chosen ones come first.
    pub fn choices(this: &Entity<Self>, cx: &App) -> Div {
        let places = this.read(cx);
        let row = |path: &String, is_chosen: bool| {
            let (this, toggled) = (this.downgrade(), path.clone());
            let toggle = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| match is_chosen {
                    true => this.remove(&toggled, cx),
                    false => this.add(toggled.clone(), cx),
                })
                .ok();
            };
            let icon = match path.ends_with('/') {
                true => IconName::Folder,
                false => IconName::File,
            };
            let icon = Icon::new(icon).color(cx.theme().colors.text_secondary);
            let (name, folder) = name_of_place(path);
            ChoiceRow::new(
                format!("invite.place-{path}"),
                name,
                icon,
                is_chosen,
                toggle,
            )
            .detail(path.trim_end_matches('/').contains('/').then_some(folder))
            .into_any_element()
        };
        let chosen = places.chosen.iter().map(|path| row(path, true));
        let found = places.found.iter().map(|path| row(path, false));
        let all: Vec<_> = chosen.chain(found).collect();
        let hint = match (places.is_full(), all.is_empty()) {
            (true, _) => Some(tr!(
                "One invitation opens up to {MOST_PLACES} places. Choose a folder to give more \
                 at once."
            )),
            (false, true) => Some(tr!("Nothing in the vault has this name.").to_string()),
            (false, false) => None,
        };
        let field = div()
            .debug_selector(|| "invite.place".to_owned())
            .child(places.query.clone());
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(field)
            .children((!all.is_empty()).then(|| rows("invite.places", all, cx)))
            .children(hint.map(|hint| note(hint, cx)))
    }

    pub fn rows(this: &Entity<Self>, cx: &App) -> Vec<SettingsRow> {
        let places = this.read(cx);
        let row = |path: &String,
                   action: &str,
                   label: Text,
                   press: fn(&mut Self, &str, &mut Context<Self>)| {
            let (this, pressed) = (this.downgrade(), path.clone());
            let id = format!("access.{action}-{path}");
            let press = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| press(this, &pressed, cx)).ok();
            };
            let (name, folder) = name_of_place(path);
            SettingsRow::new(format!("{id}-row"), name)
                .description(folder)
                .child(button(id, label, false, false, press))
        };
        let query = field(
            "access.place",
            label(places.own.as_deref()),
            places.query.clone(),
        );
        let query = match places.is_full() {
            true => query.description(tr!("One invitation opens up to {MOST_PLACES} places. \
                                           Choose a folder to give more at once.")),
            false => query,
        };
        let found = places.found.iter();
        let found = found.map(|path| {
            row(path, "add", tr!("Add"), |this, path, cx| {
                this.add(path.into(), cx)
            })
        });
        let chosen = places.chosen.iter();
        let chosen = chosen.map(|path| row(path, "remove", tr!("Remove"), Self::remove));
        [query].into_iter().chain(found).chain(chosen).collect()
    }
}

/// How people see the place, and what tells it from another one with the same name.
fn name_of_place(path: &str) -> (SharedString, SharedString) {
    let plain = path.trim_end_matches('/');
    let (parent, name) = plain.rsplit_once('/').unwrap_or(("", plain));
    let file = VaultPath::parse(name).ok().filter(|_| plain == path);
    let (kind, name) = match &file {
        None => (tr!("Folder"), name),
        Some(file) if file.is_markdown() => (tr!("Note"), note_title(file)),
        Some(_) => (tr!("File"), name),
    };
    let name = name.to_owned();
    let place = match parent {
        "" => kind.to_string(),
        parent => tr!("{kind} in {parent}"),
    };
    (name.into(), place.into())
}
