use std::{cell::RefCell, rc::Rc};

use futures::future::join_all;
use gpui::{App, Task};

use crate::Menu;

/// Puts items into a menu that is about to open.
pub type AddItems = Box<dyn FnOnce(Menu) -> Menu>;

/// Items that others give only when a person asks for a menu, such as those of plugins. Ask in
/// [`ContextMenu::prepare`](crate::ContextMenu::prepare), and add them when the menu is built.
#[derive(Clone, Default)]
pub struct LateItems(Rc<RefCell<Vec<AddItems>>>);

impl LateItems {
    /// Waits for everyone who was asked. Nothing when nobody was, so that the menu opens at once.
    pub fn wait_for(&self, asked: Vec<Task<Option<AddItems>>>, cx: &App) -> Option<Task<()>> {
        self.0.borrow_mut().clear();
        if asked.is_empty() {
            return None;
        }
        let items = self.0.clone();
        Some(cx.foreground_executor().spawn(async move {
            let found = join_all(asked).await;
            *items.borrow_mut() = found.into_iter().flatten().collect();
        }))
    }

    /// Adds the items at the end, each group after a separator. They are gone afterwards.
    pub fn add_to(&self, menu: Menu) -> Menu {
        let items = self.0.take();
        items
            .into_iter()
            .fold(menu, |menu, add| add(menu.separator()))
    }
}
