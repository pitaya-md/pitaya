use std::rc::Rc;

use gpui::{
    AnyView, App, AppContext, BorrowAppContext, Entity, Global, Render, SharedString, Window,
};
use language::{Name, tr};
use settings::{Entry, Page};
use ui::IconName;

use crate::{
    Hotkeys, VaultConfig,
    fields_page::{FieldsPage, is_shown},
    hotkeys_page::HotkeysPage,
    known_vaults::VaultsPage,
    page_parts, theme_options,
};

/// Which pages stand together in the list, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageGroup {
    #[default]
    App,
    Teams,
    Sync,
    Extensions,
}

impl PageGroup {
    pub(crate) fn title(self) -> SharedString {
        match self {
            Self::App => "Pitaya".into(),
            Self::Teams => tr!("Teams").into(),
            Self::Sync => tr!("Sync").into(),
            Self::Extensions => tr!("Extensions").into(),
        }
    }
}

type EntriesOf = Rc<dyn Fn(&App) -> Vec<Entry>>;
type BuildForApp = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;
type BuildForVault = Rc<dyn Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> AnyView>;

/// A page of the settings window.
///
/// Pages are values and not types, because one plugin type adds several of them, and a page goes
/// away when its plugin is turned off.
#[derive(Clone)]
pub struct SettingsPage {
    id: SharedString,
    title: Name,
    /// The title above the page, where the list has a shorter one below that of the group.
    heading: Option<Name>,
    icon: IconName,
    group: PageGroup,
    /// Where the page is among those of its group.
    position: usize,
    entries: EntriesOf,
    /// Leaves the page out while it has no entries.
    needs_entries: bool,
    /// Leaves the page out while a vault is open.
    is_without_vault: bool,
    content: Content,
}

#[derive(Clone)]
enum Content {
    /// Shows without a vault too.
    App(BuildForApp),
    Vault(BuildForVault),
}

impl SettingsPage {
    /// A page that has nothing to do with a vault. `build` makes its content each time that the
    /// page comes up. The window gives it its title, scrolls it and puts space around it.
    pub fn new<V: Render>(
        id: impl Into<SharedString>,
        title: impl Into<Name>,
        icon: IconName,
        build: impl Fn(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        let build = move |window: &mut Window, cx: &mut App| build(window, cx).into();
        Self::with_content(id, title, icon, Content::App(Rc::new(build)))
    }

    /// A page about the active vault. The window builds it again for another vault, and leaves it
    /// out while no vault is open. The content must not keep the [`VaultConfig`] itself, which
    /// would keep the vault open.
    pub fn for_vault<V: Render>(
        id: impl Into<SharedString>,
        title: impl Into<Name>,
        icon: IconName,
        build: impl Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        let build = move |config: &Entity<VaultConfig>, window: &mut Window, cx: &mut App| {
            build(config, window, cx).into()
        };
        Self::with_content(id, title, icon, Content::Vault(Rc::new(build)))
    }

    fn with_content(
        id: impl Into<SharedString>,
        title: impl Into<Name>,
        icon: IconName,
        content: Content,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            heading: None,
            icon,
            group: PageGroup::App,
            position: usize::MAX,
            entries: Rc::new(|_| Vec::new()),
            needs_entries: false,
            is_without_vault: false,
            content,
        }
    }

    /// Lets search find what is on the page. The `id` of an entry is the one of its
    /// [`SettingsRow`](crate::SettingsRow).
    pub fn entries(mut self, entries: impl Fn(&App) -> Vec<Entry> + 'static) -> Self {
        self.entries = Rc::new(entries);
        self
    }

    /// Lists the page in a group, before those with a higher position in it. Without a position
    /// it comes last.
    pub fn group(mut self, group: PageGroup, position: impl Into<Option<usize>>) -> Self {
        self.group = group;
        self.position = position.into().unwrap_or(usize::MAX);
        self
    }

    pub fn heading(mut self, heading: impl Into<Name>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    /// The same page with another title. Registering it does not build its content again.
    pub fn renamed(mut self, title: impl Into<Name>) -> Self {
        self.title = title.into();
        self
    }

    /// Shows the page only while no vault is open, for what is a part of another page otherwise.
    pub fn without_vault(mut self) -> Self {
        self.is_without_vault = true;
        self
    }

    pub fn id(&self) -> &SharedString {
        &self.id
    }

    pub fn title(&self) -> SharedString {
        self.title.text()
    }

    pub(crate) fn heading_text(&self) -> SharedString {
        self.heading.as_ref().unwrap_or(&self.title).text()
    }

    pub(crate) fn icon(&self) -> IconName {
        self.icon
    }

    pub(crate) fn page_group(&self) -> PageGroup {
        self.group
    }

    pub(crate) fn found_entries(&self, cx: &App) -> Vec<Entry> {
        (self.entries)(cx)
    }

    /// Whether both are the same registration, and not only pages with one id.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
            && match (&self.content, &other.content) {
                (Content::App(build), Content::App(other)) => Rc::ptr_eq(build, other),
                (Content::Vault(build), Content::Vault(other)) => Rc::ptr_eq(build, other),
                _ => false,
            }
    }

    pub(crate) fn needs_vault(&self) -> bool {
        matches!(self.content, Content::Vault(_))
    }

    pub(crate) fn build(
        &self,
        config: Option<&Entity<VaultConfig>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        match &self.content {
            Content::App(build) => Some(build(window, cx)),
            Content::Vault(build) => Some(build(config?, window, cx)),
        }
    }
}

/// The pages of the settings window. The app, its features and its plugins all add theirs here.
#[derive(Default)]
pub struct SettingsPages(Vec<SettingsPage>);

impl Global for SettingsPages {}

impl SettingsPages {
    /// Adds pages after those that are there. A page takes the place of one with the same id.
    pub fn register(pages: impl IntoIterator<Item = SettingsPage>, cx: &mut App) {
        cx.update_default_global(|all: &mut Self, _| {
            for page in pages {
                match all.0.iter_mut().find(|old| old.id == page.id) {
                    Some(old) => *old = page,
                    None => all.0.push(page),
                }
            }
            all.0.sort_by_key(|page| (page.group, page.position));
        });
    }

    /// Removes pages. A window that shows one of them shows its first page then.
    pub fn unregister(ids: &[impl AsRef<str>], cx: &mut App) {
        cx.update_default_global(|all: &mut Self, _| {
            all.0
                .retain(|page| !ids.iter().any(|id| page.id == id.as_ref()));
        });
    }

    /// Whether a page with this id shows.
    pub fn has(id: &str, cx: &App) -> bool {
        Self::shown(cx).iter().any(|page| *page.id == *id)
    }

    /// The pages that have something to show now.
    pub(crate) fn shown(cx: &App) -> Vec<SettingsPage> {
        let has_vault = crate::active_vault(cx).is_some();
        let pages = cx.try_global::<Self>().map_or(&[][..], |all| &all.0);
        let pages = pages.iter().filter(|page| {
            (has_vault && !page.is_without_vault || !has_vault && !page.needs_vault())
                && (!page.needs_entries || !page.found_entries(cx).is_empty())
        });
        pages.cloned().collect()
    }
}

/// Adds the pages of the app itself.
pub(crate) fn register_own(cx: &mut App) {
    SettingsPages::register(Page::ALL.map(own_page), cx);
}

fn own_page(page: Page) -> SettingsPage {
    let (id, title) = (page.id(), page.label());
    let icon = match page {
        Page::General => IconName::Settings,
        Page::Vaults => IconName::Book,
        Page::Appearance => IconName::Palette,
        Page::Editor => IconName::Text,
        Page::Notifications => IconName::Bell,
        Page::Hotkeys => IconName::Keyboard,
        Page::Templates => IconName::LayoutTemplate,
        Page::ImportExport => IconName::Download,
        Page::Plugins => IconName::Puzzle,
    };
    let own = match page {
        Page::Vaults => SettingsPage::new(id, title, icon, |window, cx| {
            cx.new(|cx| VaultsPage::new(window, cx))
        }),
        Page::Hotkeys => SettingsPage::for_vault(id, title, icon, |config, window, cx| {
            cx.new(|cx| HotkeysPage::new(config, window, cx))
        }),
        _ => SettingsPage::for_vault(id, title, icon, move |config, window, cx| {
            cx.new(|cx| FieldsPage::new(page, config, window, cx))
        }),
    };
    let own = own.entries(move |cx| match page {
        Page::Hotkeys => hotkey_entries(cx),
        _ => {
            let fields = page.fields().filter(|field| is_shown(*field, cx));
            let mut entries: Vec<_> = fields.map(Entry::from).collect();
            if page == Page::Appearance {
                entries.extend(theme_options::entries(cx));
            }
            entries.extend(page_parts::entries(page, cx));
            entries
        }
    });
    let group = match page {
        Page::Plugins => PageGroup::Extensions,
        _ => PageGroup::App,
    };
    let position = Page::ALL.iter().position(|other| *other == page);
    SettingsPage {
        needs_entries: true,
        ..own.group(group, position)
    }
}

fn hotkey_entries(cx: &App) -> Vec<Entry> {
    let commands = Hotkeys::commands(cx).iter();
    let entries = commands.map(|command| Entry {
        id: command.hotkey().id.clone(),
        section: tr!("Shortcut · {group}", group = command.group()).into(),
        label: command.label().as_ref().into(),
        description: "".into(),
        keywords: vec![
            tr!("shortcut").into(),
            tr!("hotkey").into(),
            tr!("keyboard").into(),
            tr!("key binding").into(),
            command.english_label().as_ref().into(),
        ],
    });
    entries.collect()
}
