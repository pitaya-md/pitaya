//! Pip in the right sidebar: the account that answers, the conversations of a vault, and the panel.
//! What Pip does is in `agent`, and what it may read in `memory`.

mod account;
mod chat;
mod chats;
mod motion;
mod note_choice;
mod panel;
mod shown;
mod steps;
mod view;

use std::{io, thread};

use async_channel::Receiver;
use gpui::{App, SharedString};
use language::tr;
use ui::IconName;
use workspace::{Command, Commands, IdTaken, MenuName, PanelKinds, actions::ShowPanel};

pub use account::{AccountState, Payer, PipAccount, PipServices};
pub use chat::{Chat, Problem};
pub use chats::Chats;
pub use panel::PipPanel;

language::translations!();

/// Adds the panel and its command. Call it after `agent_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    if !cx.has_global::<PipServices>() {
        cx.set_global(PipServices::of_the_system());
    }
    PanelKinds::add(PipPanel::kind(), cx)?;
    let show = Command::new("view.pip", tr!("Show Pip"), ShowPanel(PipPanel::ID.into()))
        .also_called(&["AI", "assistant", "chat", "ChatGPT", "Claude"])
        .icon(IconName::Pip)
        .menu(MenuName::View, 1);
    Commands::register(tr!("View"), [show], cx)
}

/// Work that can block for minutes, which would keep the threads of the app from their own.
fn on_own_thread<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<Receiver<T>> {
    let (sender, done) = async_channel::bounded(1);
    let thread = thread::Builder::new().name(name.to_owned());
    // Nobody waits any more when the window is gone.
    thread.spawn(move || sender.send_blocking(work()).ok())?;
    Ok(done)
}

fn sentence(error: &impl std::fmt::Display) -> SharedString {
    let text = error.to_string();
    let mut letters = text.chars();
    let start = letters.next().into_iter().flat_map(char::to_uppercase);
    start.chain(letters).collect::<String>().into()
}
