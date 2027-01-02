//! Comments on the text of notes: the marks in the note and the threads in the right sidebar.

mod composer;
mod marks;
mod note_comments;
mod notices;
mod panel;
mod vault_comments;

use gpui::{App, Context, Window};
use language::tr;
use ui::{IconName, Toast, ToastKind};
use workspace::{
    Command, Commands, IdTaken, KeyScope, MenuName, NoteExtension, NoteExtensions, NoteView,
    PanelKinds, Workspace, actions::ShowPanel,
};

language::translations!();

pub use composer::Composer;
pub use marks::Marks;
pub use note_comments::{NoteComments, Target};
pub use panel::CommentsPanel;

/// The command that comments on the selected text.
pub(crate) const ADD: &str = "comments.add";

/// Adds the panel, the marks and the commands. Call it after `workspace::init` and `sync_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    vault_comments::init(cx);
    notices::init(cx);
    PanelKinds::add(CommentsPanel::kind(), cx)?;
    NoteExtensions::add(NoteExtension::new("comments", Marks::attach), cx)?;
    let commands = [
        Command::in_workspace(ADD, tr!("Add Comment"), add)
            .keys("cmd-alt-m")
            .scope(KeyScope::Editor)
            .menu(MenuName::Edit, 3)
            .icon(IconName::ChatQuote),
        Command::in_workspace(
            "comments.next",
            tr!("Next Comment"),
            |workspace, window, cx| {
                step(true, workspace, window, cx);
            },
        ),
        Command::in_workspace(
            "comments.previous",
            tr!("Previous Comment"),
            |workspace, window, cx| step(false, workspace, window, cx),
        ),
    ];
    Commands::register(tr!("Comments"), commands, cx)?;
    let show = Command::new(
        "view.comments",
        tr!("Show Comments"),
        ShowPanel(CommentsPanel::ID.into()),
    );
    Commands::register(tr!("View"), [show.menu(MenuName::View, 1)], cx)
}

/// Lets the user comment on the selected text.
fn add(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(view) = commented_note(workspace, cx) {
        let selection = view.read(cx).editor().read(cx).selections().primary();
        let document = view.read(cx).document().clone();
        let note = NoteComments::of(workspace.vault(), &document, cx);
        let started = note.update(cx, |note, cx| note.start_draft(selection.range(), cx));
        if let Err(problem) = started {
            workspace.show_toast(Toast::new(ToastKind::Info, problem), cx);
        }
    }
    workspace.show_panel(CommentsPanel::ID, window, cx);
}

/// Goes to the next open thread, or the one before, and starts over at the end.
fn step(
    is_forward: bool,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(view) = commented_note(workspace, cx) else {
        return;
    };
    let caret = view.read(cx).editor().read(cx).selections().primary().head;
    let document = view.read(cx).document().clone();
    let note = NoteComments::of(workspace.vault(), &document, cx);
    let Some((thread, place)) = note.read(cx).next_thread(caret, is_forward) else {
        return;
    };
    workspace.show_panel(CommentsPanel::ID, window, cx);
    let path = document.read(cx).path().clone();
    workspace.open_path(path, Some(place), window, cx);
    note.update(cx, |note, cx| note.set_current(Some(thread), cx));
}

/// The note in the active tab. Other text files have no comments.
fn commented_note(workspace: &Workspace, cx: &App) -> Option<gpui::Entity<NoteView>> {
    let view = workspace.pane().read(cx).active_note()?;
    view.read(cx).preview().is_some().then_some(view)
}
