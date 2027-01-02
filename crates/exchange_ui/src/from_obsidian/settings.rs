use std::{
    collections::BTreeMap,
    fmt::Display,
    fs, slice,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use anyhow::Result;
use gpui::{App, AppContext, AsyncApp, Entity};
use graph_ui::Group;
use language::tr;
use live_index::LiveIndex;
use notes_index::Bookmarks;
use obsidian::{
    Appearance, ConvertedTheme, FontReason, Graph, GraphGroup, Hotkey, LeftOutFont, LeftOutOptions,
    ObsidianTheme, Preferences, PropertyKind, Scheme,
};
use property_ui::VaultProperties;
use search::Filter;
use settings::{
    AppearanceSettings, ColorScheme, FontFamily, FontSize, Overrides, Shortcut, VaultSettings,
};
use settings_ui::{Command, Hotkeys};
use sync_ui::VaultSync;
use theme::Manifest;
use vault::{Vault, VaultPath};
use workspace::OpenVault;

use crate::parts::count;

/// Where Pitaya looks for the themes of a vault.
const THEMES: &str = ".pitaya/themes";

/// What came into the settings of a vault.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub themes: usize,
    pub has_look: bool,
    pub templates: usize,
    pub bookmarks: usize,
    pub properties: usize,
    pub hotkeys: usize,
    /// Commands with new keys that run another command too.
    pub shared_keys: Vec<String>,
    pub has_settings: bool,
    pub has_graph: bool,
    pub problems: Vec<String>,
}

/// Which theme is being converted. A large one takes many seconds.
#[derive(Debug)]
pub(crate) struct ThemeSteps {
    names: Vec<String>,
    current: AtomicUsize,
    is_cancelled: AtomicBool,
}

impl ThemeSteps {
    pub fn new(themes: &[ObsidianTheme]) -> Self {
        Self {
            names: themes.iter().map(|theme| theme.name.clone()).collect(),
            current: AtomicUsize::new(0),
            is_cancelled: AtomicBool::new(false),
        }
    }

    /// Leaves out the themes that did not have their turn.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn text(&self) -> String {
        let current = self.current.load(Ordering::Relaxed);
        match self.names.get(current) {
            Some(name) => tr!(
                "Converting the theme {name} ({current} of {names})…",
                current = current + 1,
                names = self.names.len()
            ),
            None => tr!("Adding the settings…").to_string(),
        }
    }
}

/// Adds what the vault does not have yet. Only with `replaces_settings` it changes what is there:
/// where attachments and daily notes go.
pub(crate) async fn apply(
    preferences: Preferences,
    themes: Vec<ObsidianTheme>,
    steps: Arc<ThemeSteps>,
    replaces_settings: bool,
    vault: Entity<OpenVault>,
    cx: &mut AsyncApp,
) -> Applied {
    let mut applied = Applied::default();
    let Preferences {
        appearance,
        attachments,
        daily_notes,
        templates,
        bookmarks,
        properties,
        graph,
        hotkeys,
        ..
    } = preferences;

    let daily = daily_notes
        .as_ref()
        .and_then(|daily| daily.template.clone());
    let files = vault.read_with(cx, |vault, _| vault.vault().clone());
    let added =
        cx.background_spawn(async move { obsidian::add_templates(files, templates, daily) });
    let mut daily_template = None;
    match added.await {
        Ok((count, id)) => (applied.templates, daily_template) = (count, id),
        Err(error) => applied.problems.push(tr!("Templates: {error}")),
    }

    let files = vault.read_with(cx, |vault, _| vault.vault().clone());
    let added =
        cx.background_spawn(async move { add_themes(&files, &themes, &steps, &appearance) });
    let (look, count, problems) = added.await;
    applied.themes = count;
    applied.problems.extend(problems);
    let has_options = !look.0.theme_options.is_empty();
    let (has_look, is_kept) = cx.update(|cx| {
        let settings = vault.read(cx).config().read(cx).settings.clone();
        let current = settings.read(cx).get().appearance.clone();
        let new = look.over(&current);
        let is_new = new != current;
        let is_kept = is_new && shares_settings(&vault, cx);
        if is_new && !is_kept {
            settings.update(cx, |settings, cx| {
                settings.update(move |settings| settings.appearance = new.clone(), cx);
            });
        }
        (is_new && !is_kept, is_kept)
    });
    applied.has_look = has_look;
    if is_kept {
        let what = match has_options {
            true => tr!("The theme and its options, which are not as in Obsidian,"),
            false => tr!("The theme"),
        };
        applied.problems.push(tr!(
            "The look: the settings of this vault sync, so it would change for everyone. {what} \
             can be chosen on the Appearance page"
        ));
    }

    if !bookmarks.is_empty() {
        let added = cx.update(|cx| add_bookmarks(bookmarks, &vault, cx));
        match added.await {
            Ok(count) => applied.bookmarks = count,
            Err(error) => applied.problems.push(tr!("Bookmarks: {error}")),
        }
    }
    if !properties.is_empty() {
        let added = cx.update(|cx| add_properties(properties, &vault, cx));
        match added.await {
            Ok(count) => applied.properties = count,
            Err(error) => applied.problems.push(tr!("Properties: {error}")),
        }
    }
    let (has_graph, problems) = cx.update(|cx| add_graph(graph, &vault, cx));
    applied.has_graph = has_graph;
    applied.problems.extend(problems);
    cx.update(|cx| add_hotkeys(hotkeys, &mut applied, &vault, cx));
    if replaces_settings && (attachments.is_some() || daily_notes.is_some()) {
        applied.has_settings = true;
        cx.update(|cx| {
            let settings = vault.read(cx).config().read(cx).settings.clone();
            settings.update(cx, |settings, cx| {
                let change = move |settings: &mut VaultSettings| {
                    if let Some(attachments) = &attachments {
                        attachments.apply_to(settings);
                    }
                    if let Some(daily_notes) = &daily_notes {
                        daily_notes.apply_to(settings, daily_template.as_deref());
                    }
                };
                settings.update(change, cx);
            });
        });
    }
    applied
}

/// Whether a change of the settings reaches the other people and computers of the vault.
pub(super) fn shares_settings(vault: &Entity<OpenVault>, cx: &mut App) -> bool {
    let sync = VaultSync::of(vault, cx);
    let preferences = sync.read(cx).linked_preferences();
    preferences.is_some_and(|preferences| preferences.sync_settings)
}

/// What the vault looks like where the person left the choice to Pitaya.
struct Look(AppearanceSettings);

impl Look {
    fn new(theirs: &Appearance, theme: Option<String>) -> Self {
        let mut look = AppearanceSettings::default();
        if let Some(theme) = theme {
            look.theme = theme.into();
        }
        if let Some(scheme) = theirs.scheme {
            look.color_scheme = match scheme {
                Scheme::System => ColorScheme::System,
                Scheme::Light => ColorScheme::Light,
                Scheme::Dark => ColorScheme::Dark,
            };
        }
        if let Some(accent) = &theirs.accent {
            look.accent_color = accent.as_str().into();
        }
        if let Some(font) = &theirs.interface_font {
            look.ui_font_family = FontFamily::named(font);
        }
        if let Some(font) = &theirs.text_font {
            look.editor_font_family = FontFamily::named(font);
        }
        if let Some(size) = theirs.text_size {
            look.editor_font_size = FontSize::clamped(size);
        }
        Self(look)
    }

    /// Leaves everything that the person chose in Pitaya.
    fn over(self, current: &AppearanceSettings) -> AppearanceSettings {
        let (default, mut look) = (AppearanceSettings::default(), current.clone());
        macro_rules! take {
            ($($field:ident)*) => {$(
                if look.$field == default.$field {
                    look.$field = self.0.$field;
                }
            )*};
        }
        for (theme, options) in self.0.theme_options {
            look.theme_options.entry(theme).or_insert(options);
        }
        take!(theme color_scheme accent_color ui_font_family editor_font_family editor_font_size);
        look
    }
}

/// Converts the themes that the vault does not have yet. Returns the look with the one in use, how
/// many are new, and what went wrong.
fn add_themes(
    vault: &Vault,
    themes: &[ObsidianTheme],
    steps: &ThemeSteps,
    appearance: &Appearance,
) -> (Look, usize, Vec<String>) {
    let (mut used, mut count, mut problems) = (None, 0, Vec::new());
    let mut options = AppearanceSettings::default().theme_options;
    let mut left_out = LeftOutOptions::default();
    for (index, theme) in themes.iter().enumerate() {
        if steps.is_cancelled.load(Ordering::Relaxed) {
            problems.push(tr!(
                "Theme {name}: the import was cancelled",
                name = theme.name
            ));
            continue;
        }
        steps.current.store(index, Ordering::Relaxed);
        let (id, is_known) = place_of(theme, vault);
        if !is_known {
            let added = theme.convert(&id).map_err(|error| error.to_string());
            let added = added.and_then(|theme| {
                add_theme(vault, &theme).map_err(|error| format!("{error:#}"))?;
                Ok(theme)
            });
            let added = match added {
                Ok(added) => added,
                Err(problem) => {
                    problems.push(tr!("Theme {name}: {problem}", name = theme.name));
                    continue;
                }
            };
            count += 1;
            left_out.count += added.left_out.count;
            left_out.chosen += added.left_out.chosen;
            problems.extend(font_problems(&theme.name, &added.left_out_fonts));
            let icons = added.left_out_icons.iter().map(|icon| icon.reason);
            problems.extend(file_problems(&theme.name, icons, icons_of));
            let pictures = added.left_out_pictures.iter().copied();
            problems.extend(file_problems(
                &theme.name,
                tr!("background picture"),
                pictures,
            ));
            if !added.choices.is_empty() {
                options.insert(id.clone(), added.choices.into());
            }
        }
        if appearance.theme.as_ref() == Some(&theme.name) {
            if is_known && theme.has_choices() {
                problems.push(tr!(
                    "Theme {name}: it was in this vault already, so its options stay as they are",
                    name = theme.name
                ));
            }
            used = Some(id);
        }
    }
    steps.current.store(themes.len(), Ordering::Relaxed);
    if left_out.count > 0 {
        problems.push(tr!(
            "Options of themes: {count} change what Pitaya does not have, or in a \
                           way that it cannot follow. You had changed {chosen} of them",
            count = left_out.count,
            chosen = left_out.chosen
        ));
    }
    let mut look = Look::new(appearance, used);
    look.0.theme_options = options;
    (look, count, problems)
}

/// One line for each reason why fonts of a theme did not come along.
fn font_problems(theme: &str, left_out: &[LeftOutFont]) -> Vec<String> {
    let mut reasons: BTreeMap<FontReason, Vec<&str>> = BTreeMap::new();
    for font in left_out {
        reasons.entry(font.reason).or_default().push(&font.family);
    }
    let problems = reasons.into_iter().map(|(reason, families)| {
        let fonts = match families.len() {
            1 => tr!("the font"),
            _ => tr!("the fonts"),
        };
        let families = families.join(", ");
        tr!("Theme {theme}: {fonts} {families} did not come along, because {reason}")
    });
    problems.collect()
}

/// One line for each reason why files of a theme did not come along.
fn file_problems<R: Ord + Display>(
    theme: &str,
    left_out: impl Iterator<Item = R>,
    files_of: fn(usize) -> String,
) -> Vec<String> {
    let mut reasons: BTreeMap<R, usize> = BTreeMap::new();
    for reason in left_out {
        *reasons.entry(reason).or_default() += 1;
    }
    let problems = reasons.into_iter().map(|(reason, count)| {
        let files = files_of(count);
        tr!("Theme {theme}: {files} did not come along, because {reason}")
    });
    problems.collect()
}

fn icons_of(count: usize) -> String {
    tr!(count, one: "{count} icon", other: "{count} icons")
}

fn pictures_of(count: usize) -> String {
    tr!(count, one: "{count} background picture", other: "{count} background pictures")
}

/// The id for a theme, and whether the vault has it already. Another theme can have the id that the
/// name gives.
fn place_of(theme: &ObsidianTheme, vault: &Vault) -> (String, bool) {
    let first = theme.id();
    let mut id = first.clone();
    let mut number = 2;
    loop {
        let folder = vault.location().join(THEMES).join(&id);
        if fs::symlink_metadata(&folder).is_err() {
            return (id, false);
        }
        let manifest = Manifest::read_in(&folder).ok();
        let manifest = manifest.and_then(|text| Manifest::parse(&text).ok());
        if manifest.is_some_and(|manifest| *manifest.display_name == theme.display_name()) {
            return (id, true);
        }
        id = format!("{first}-{number}");
        number += 1;
    }
}

fn add_theme(vault: &Vault, theme: &ConvertedTheme) -> Result<()> {
    let folder = VaultPath::parse(THEMES)?.resolve(&theme.id)?;
    vault.import_folder(&folder, |folder| {
        for (name, text) in &theme.files {
            fs::write(folder.join(name), text)?;
        }
        for (path, asset) in &theme.assets {
            let location = folder.join(path);
            if let Some(folder) = location.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(location, asset)?;
        }
        Ok(())
    })
}

/// Takes the options of the graph that the person left as they were in Pitaya. Returns whether it
/// took any, and why others stayed out.
fn add_graph(theirs: Graph, vault: &Entity<OpenVault>, cx: &mut App) -> (bool, Vec<String>) {
    let mut problems = Vec::new();
    let mut works = |search: &str| match Filter::parse(search) {
        Ok(_) => true,
        Err(error) => {
            problems.push(tr!("The search “{search}” of the graph: {error}"));
            false
        }
    };
    let search = theirs.search.filter(|search| works(search));
    let groups = theirs.groups.into_iter();
    let groups: Vec<_> = groups
        .filter(|group| works(&group.search))
        .map(|GraphGroup { search, color }| Group { search, color })
        .collect();
    let groups = (!groups.is_empty()).then_some(groups);

    let root = vault.read(cx).vault().location().to_owned();
    let current = graph_ui::Options::of_vault(&root, cx);
    let mine = current.clone();
    let theirs = graph_ui::Options {
        search: search.unwrap_or(mine.search),
        tags: theirs.tags.unwrap_or(mine.tags),
        attachments: theirs.attachments.unwrap_or(mine.attachments),
        existing_only: theirs.existing_only.unwrap_or(mine.existing_only),
        orphans: theirs.orphans.unwrap_or(mine.orphans),
        groups: groups.unwrap_or(mine.groups),
        arrows: theirs.arrows.unwrap_or(mine.arrows),
        text_fade: theirs.text_fade.unwrap_or(mine.text_fade),
        node_size: theirs.node_size.unwrap_or(mine.node_size),
        link_thickness: theirs.link_thickness.unwrap_or(mine.link_thickness),
        center_force: theirs.center_force.unwrap_or(mine.center_force),
        repel_force: theirs.repel_force.unwrap_or(mine.repel_force),
        link_force: theirs.link_force.unwrap_or(mine.link_force),
        link_distance: theirs.link_distance.unwrap_or(mine.link_distance),
    };
    let theirs = theirs.within_limits();
    let (default, mut options) = (graph_ui::Options::default(), current.clone());
    let mut kept = 0;
    macro_rules! take {
        ($($field:ident)*) => {$(
            if theirs.$field != options.$field {
                if options.$field == default.$field {
                    options.$field = theirs.$field;
                } else {
                    kept += 1;
                }
            }
        )*};
    }
    take!(search tags attachments existing_only orphans groups);
    take!(arrows text_fade node_size link_thickness);
    take!(center_force repel_force link_force link_distance);
    if kept > 0 {
        let options = tr!(count = kept, one: "{count} option", other: "{count} options");
        problems.push(tr!(
            "{options} of the graph, because you had chosen something else here"
        ));
    }
    let is_new = options != current;
    if is_new {
        options.save(&root, cx);
    }
    (is_new, problems)
}

/// Gives the commands that the person left as they were in Pitaya the keys that they have in
/// Obsidian.
fn add_hotkeys(
    theirs: Vec<Hotkey>,
    applied: &mut Applied,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) {
    let preferences = VaultSync::of(vault, cx).read(cx).linked_preferences();
    let is_shared = preferences.is_some_and(|preferences| preferences.sync_hotkeys);
    let store = vault.read(cx).config().read(cx).hotkeys.clone();
    let mine = store.read(cx).get().clone();
    let all = Hotkeys::commands(cx);
    let of = |id: &str| all.iter().find(|command| &*command.hotkey().id == id);
    let (mut new, mut added, mut kept) = (mine.clone(), Vec::new(), Vec::new());
    for Hotkey { command, keys } in theirs {
        let Some(command) = of(command) else {
            continue;
        };
        let hotkey = command.hotkey();
        if mine.keys(hotkey).contains(&slice::from_ref(&keys)) {
            continue;
        }
        if mine.get(&hotkey.id).is_some() {
            kept.push(command.label());
            continue;
        }
        new.assign(hotkey, Some(keys.clone()));
        added.push((command, keys));
    }
    let taken_by = |overrides: &Overrides, command: &Command, keys: &Shortcut| {
        let others = all.iter().map(Command::hotkey);
        let taken = overrides.conflicts(slice::from_ref(keys), command.hotkey(), others);
        taken.map(|other| other.id.clone()).collect::<Vec<_>>()
    };
    added.retain(|(command, keys)| {
        let taken = taken_by(&new, command, keys);
        let is_chosen = taken.iter().any(|id| mine.get(id).is_some());
        if is_chosen {
            new.reset(&command.hotkey().id);
            kept.push(command.label());
        }
        !is_chosen
    });

    if !kept.is_empty() {
        applied.problems.push(tr!(
            "The shortcuts of {commands}, because you had chosen something else here",
            commands = kept.join(", ")
        ));
    }
    if added.is_empty() {
        return;
    }
    if is_shared {
        let hotkeys = tr!(
            count = added.len(),
            one: "{count} keyboard shortcut",
            other: "{count} keyboard shortcuts"
        );
        applied.problems.push(tr!(
            "{hotkeys}: the shortcuts of this vault sync, so they would change for everyone. \
             They can be chosen on the Hotkeys page"
        ));
        return;
    }
    applied.hotkeys = added.len();
    let shared = added
        .iter()
        .filter(|(command, keys)| !taken_by(&new, command, keys).is_empty());
    applied.shared_keys = shared
        .map(|(command, _)| command.label().to_string())
        .collect();
    store.update(cx, |store, cx| {
        store.update(move |overrides| *overrides = new.clone(), cx);
    });
}

fn add_bookmarks(
    paths: Vec<VaultPath>,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> impl Future<Output = Result<usize, notes_index::BookmarksError>> + use<> {
    let index = LiveIndex::of(vault, cx);
    let count = paths.len();
    let changed = index.update(cx, |index, cx| {
        index.change_bookmarks(
            move |vault| {
                for path in &paths {
                    Bookmarks::set(vault, path, true)?;
                }
                Ok(())
            },
            cx,
        )
    });
    async move { changed.await.map(|()| count) }
}

fn add_properties(
    properties: Vec<(String, PropertyKind)>,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> impl Future<Output = Result<usize, property_ui::VaultSchemaError>> + use<> {
    let known = VaultProperties::of(vault, cx);
    known.update(cx, |known, cx| {
        known.change(
            move |schema, types, factory| {
                obsidian::add_properties(&properties, schema, types, factory)
            },
            cx,
        )
    })
}
