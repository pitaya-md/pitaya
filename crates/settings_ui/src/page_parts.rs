//! What other crates add to the pages of the app, such as the account on the General page.

use std::rc::Rc;

use gpui::{AnyView, App, BorrowAppContext, Entity, Global, Render, Window};
use language::Text;
use settings::{Entry, Page};

use crate::VaultConfig;

/// Where on a page a part shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartPlace {
    /// Before the first section. The part keeps its own distance to it, so that an empty one takes
    /// no place.
    Start,
    /// As the first rows of the section with this title.
    Rows(Text),
    /// After the last section.
    End,
}

type Entries = Rc<dyn Fn(&App) -> Vec<Entry>>;
type Build = Rc<dyn Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> AnyView>;

/// A part of a page. The page builds it each time that it comes up. The part must not keep the
/// [`VaultConfig`], which would keep the vault open.
#[derive(Clone)]
pub struct PagePart {
    page: Page,
    place: PartPlace,
    entries: Entries,
    build: Build,
}

#[derive(Default)]
struct PageParts(Vec<PagePart>);

impl Global for PageParts {}

impl PagePart {
    pub fn new<V: Render>(
        page: Page,
        place: PartPlace,
        build: impl Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        Self {
            page,
            place,
            entries: Rc::new(|_| Vec::new()),
            build: Rc::new(move |config, window, cx| build(config, window, cx).into()),
        }
    }

    /// Lets search find what is in the part.
    pub fn entries(mut self, entries: impl Fn(&App) -> Vec<Entry> + 'static) -> Self {
        self.entries = Rc::new(entries);
        self
    }

    pub fn add(self, cx: &mut App) {
        cx.update_default_global(|parts: &mut PageParts, _| parts.0.push(self));
    }
}

fn of_page(page: Page, cx: &App) -> impl Iterator<Item = &PagePart> {
    let parts = cx.try_global::<PageParts>();
    let parts = parts.into_iter().flat_map(|parts| &parts.0);
    parts.filter(move |part| part.page == page)
}

pub(crate) fn entries(page: Page, cx: &App) -> Vec<Entry> {
    of_page(page, cx)
        .flat_map(|part| (part.entries)(cx))
        .collect()
}

pub(crate) fn build(
    page: Page,
    config: &Entity<VaultConfig>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<(PartPlace, AnyView)> {
    let parts: Vec<_> = of_page(page, cx).cloned().collect();
    let parts = parts.into_iter();
    parts
        .map(|part| (part.place, (part.build)(config, window, cx)))
        .collect()
}
