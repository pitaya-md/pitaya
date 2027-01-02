//! Adds Pitaya as an MCP server to the agents on this computer, and takes it out again.
//!
//! An [`Agent`] first makes a [`Plan`], which says exactly what would change. Nothing changes until
//! the plan is applied, and a plan that no longer fits what is there does nothing.

mod agent;
mod cli;
mod command;
mod file;
mod json;
mod places;
mod server;
mod skill;
mod toml;

use language::tr;
use std::{io, path::PathBuf};

pub use agent::{AGENTS, Agent};
pub use cli::{Link, command_in_skill};
pub use file::FileEdit;
pub use places::Places;
pub use server::Server;
pub use skill::{text as skill_text, text_for as skill_text_for};

pub use command::CommandLine;

language::translations!();

/// What a person confirms before it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Everything is as it should be.
    Nothing,
    Edit(FileEdit),
    /// Commands of the agent itself, one after the other.
    Run(Vec<CommandLine>),
    /// Several changes, in this order. A later failure leaves the earlier ones in place.
    Together(Vec<Plan>),
    /// A file that Connect wrote and Disconnect takes away.
    Remove(PathBuf),
}

impl Plan {
    pub fn apply(&self) -> Result<(), SetupError> {
        match self {
            Self::Nothing => Ok(()),
            Self::Edit(edit) => edit.apply(),
            Self::Run(commands) => commands.iter().try_for_each(CommandLine::run),
            Self::Together(steps) => steps.iter().try_for_each(Plan::apply),
            Self::Remove(path) => match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(SetupError::Io {
                    path: path.clone(),
                    error,
                }),
            },
        }
    }

    pub(crate) fn together(steps: Vec<Plan>) -> Self {
        let mut steps: Vec<_> = steps
            .into_iter()
            .filter(|step| *step != Self::Nothing)
            .collect();
        match steps.len() {
            0 => Self::Nothing,
            1 => steps.remove(0),
            _ => Self::Together(steps),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// The person has to do it, with the text of [`Server`].
    #[error("{}", tr!("Pitaya cannot do this for the agent"))]
    ByHand,
    #[error("{}", tr!("the pitaya command is not installed"))]
    NoCli,
    #[error(
        "{}",
        tr!(
            "{file} has comments or is not valid, so Pitaya leaves it as it is",
            file = .0.display()
        )
    )]
    Unreadable(PathBuf),
    #[error(
        "{}",
        tr!("{file} changed in the meantime, so nothing was written", file = .0.display())
    )]
    Changed(PathBuf),
    #[error("{}: {error}", path.display())]
    Io { path: PathBuf, error: io::Error },
    #[error("{}", tr!("{program} did not do it: {output}"))]
    Failed { program: String, output: String },
}
