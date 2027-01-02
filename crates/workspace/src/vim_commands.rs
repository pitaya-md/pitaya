//! The commands that Vim mode takes after `:`.

use gpui::{Action, App};
use language::{Text, tr};
use vim::{ExCommand, ExCommands};

use crate::{
    actions::{CloseTab, Save},
    commands::Commands,
};

/// The names that people know from Vim. The others are the ids of the app's commands.
pub(crate) fn init(cx: &mut App) {
    ExCommands::set(
        |cx| {
            let known: [(&[&str], Text, &[&dyn Action]); 3] = [
                (&["w", "write"], tr!("Save"), &[&Save]),
                (&["q", "quit"], tr!("Close Tab"), &[&CloseTab]),
                (&["wq", "x"], tr!("Save and Close Tab"), &[&Save, &CloseTab]),
            ];
            let known = known.into_iter().flat_map(|(names, label, actions)| {
                names.iter().map(move |name| ExCommand {
                    name: (*name).into(),
                    label: label.into(),
                    actions: actions.iter().map(|it| it.boxed_clone()).collect(),
                })
            });
            let of_app = Commands::all(cx).iter().map(|command| ExCommand {
                name: command
                    .id()
                    .replace(|c: char| !c.is_alphanumeric(), "_")
                    .into(),
                label: command.label(),
                actions: vec![command.action().boxed_clone()],
            });
            known.chain(of_app).collect()
        },
        cx,
    );
}
