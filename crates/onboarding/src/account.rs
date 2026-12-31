use std::{path::PathBuf, rc::Rc};

use gpui::{AnyView, AnyWindowHandle, App, Context, Entity, Global, Render, WeakEntity, Window};

use crate::page::Page;

/// Where the person goes in to a vault of an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    Account,
    /// A server that the person names first.
    Server,
    /// An invitation, which the person pastes or whose link opened the app.
    Invitation,
}

/// The screens about an account, which the page shows in its middle. The crate that knows the
/// servers draws them, and comes back through [`Start`].
///
/// The page calls these while it changes itself, so they may use [`Start`] only later.
pub trait AccountScreens: Render {
    /// Whether [`go_back`](Self::go_back) leads somewhere from the screen that shows.
    fn can_go_back(&self) -> bool;

    /// Shows the screen before this one. Returns false when the page has to show its own.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;

    /// The person comes back from a screen of the page.
    fn come_back(&mut self, cx: &mut Context<Self>);

    /// Makes a vault of the account from a folder and opens it with [`Start::open`].
    fn connect(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>);
}

type GoBack = dyn Fn(&mut Window, &mut App) -> bool;
type Connect = dyn Fn(PathBuf, &mut Window, &mut App);

#[derive(Clone)]
pub struct Account {
    pub(crate) view: AnyView,
    pub(crate) can_go_back: Rc<dyn Fn(&App) -> bool>,
    pub(crate) go_back: Rc<GoBack>,
    pub(crate) come_back: Rc<dyn Fn(&mut App)>,
    pub(crate) connect: Rc<Connect>,
}

impl<V: AccountScreens> From<Entity<V>> for Account {
    fn from(view: Entity<V>) -> Self {
        let [asked, back, again, connected] = [&view; 4].map(Entity::clone);
        Self {
            view: view.into(),
            can_go_back: Rc::new(move |cx| asked.read(cx).can_go_back()),
            go_back: Rc::new(move |window, cx| {
                back.update(cx, |screens, cx| screens.go_back(window, cx))
            }),
            come_back: Rc::new(move |cx| again.update(cx, |screens, cx| screens.come_back(cx))),
            connect: Rc::new(move |folder, window, cx| {
                connected.update(cx, |screens, cx| screens.connect(folder, window, cx));
            }),
        }
    }
}

/// Shows a door in a window where nothing goes on yet. Returns false when there is none.
pub fn enter(door: Door, cx: &mut App) -> bool {
    let pages = cx.try_global::<Pages>().into_iter();
    let mut pages = pages.flat_map(|pages| &pages.0);
    let free = pages.find(|(page, _)| {
        let page = page.upgrade();
        page.is_some_and(|page| page.read(cx).is_free())
    });
    let Some((page, window)) = free.cloned() else {
        return false;
    };
    cx.defer(move |cx| {
        let entered = window.update(cx, |_, window, cx| {
            window.activate_window();
            page.update(cx, |page, cx| page.enter(door, window, cx))
        });
        if !matches!(entered, Ok(Ok(()))) {
            log::warn!("the window for an account is gone");
        }
    });
    true
}

/// The pages of the windows without a vault.
#[derive(Default)]
pub(crate) struct Pages(Vec<(WeakEntity<Page>, AnyWindowHandle)>);

impl Global for Pages {}

impl Pages {
    pub(crate) fn add(page: WeakEntity<Page>, window: AnyWindowHandle, cx: &mut App) {
        let pages = &mut cx.default_global::<Self>().0;
        pages.retain(|(page, _)| page.upgrade().is_some());
        pages.push((page, window));
    }
}

type Enter = fn(Door, Start, &mut Window, &mut App) -> Account;

/// Leads from the page into an account. Without it, the page is only about this computer.
#[derive(Clone, Copy)]
pub struct Accounts(Enter);

impl Global for Accounts {}

impl Accounts {
    pub fn set(enter: Enter, cx: &mut App) {
        cx.set_global(Self(enter));
    }

    pub(crate) fn enter(door: Door, start: Start, window: &mut Window, cx: &mut App) -> Account {
        (cx.global::<Self>().0)(door, start, window, cx)
    }
}

/// The page, for the screens about an account.
#[derive(Clone)]
pub struct Start(pub(crate) WeakEntity<Page>);

impl Start {
    fn update(&self, cx: &mut App, change: impl FnOnce(&mut Page, &mut Context<Page>)) {
        self.0.update(cx, change).ok();
    }

    /// Ends with the account and shows the first screen.
    pub fn leave(&self, cx: &mut App) {
        self.update(cx, Page::leave_account);
    }

    /// Asks for the name of a new vault, which the account gets too.
    pub fn create_vault(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.start_creating(window, cx));
    }

    /// Asks for a folder that is there, which becomes a vault of the account.
    pub fn choose_folder(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.choose_folder(window, cx));
    }

    pub fn open(&self, folder: PathBuf, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.open_from_account(folder, window, cx));
    }
}
