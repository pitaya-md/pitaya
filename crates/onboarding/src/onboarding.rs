//! What a person sees before there is a vault: the page that opens or makes one, and what a new
//! vault starts with. Everything after that belongs to other crates, which this one only leads to.

mod account;
mod after_opening;
pub mod bridge;
mod folder;
pub mod motion;
mod page;
pub mod pieces;
mod screens;

use gpui::{App, AppContext};
use workspace::{IdTaken, StartPage};

pub use account::{Account, AccountScreens, Accounts, Door, Start, enter};
pub use after_opening::is_untouched;
pub use folder::{CreateError, create as create_folder, place};
use page::Page;
pub use page::usual_place;

language::translations!();

/// Gives windows without a vault their page. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    after_opening::init(cx);
    StartPage::set(
        |failure, window, cx| cx.new(|cx| Page::new(failure, window, cx)).into(),
        cx,
    );
    Ok(())
}
