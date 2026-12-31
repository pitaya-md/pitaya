use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
};

use crate::{SetupError, server::quoted};

/// A command of an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub(crate) name: &'static str,
    pub(crate) program: PathBuf,
    pub(crate) arguments: Vec<String>,
    pub(crate) path: Option<OsString>,
}

impl CommandLine {
    /// The command as a person reads it.
    pub fn text(&self) -> String {
        let words = self.arguments.iter();
        let words = words.map(|word| quoted(word, cfg!(windows)).unwrap_or_else(|| word.clone()));
        let words: Vec<_> = std::iter::once(self.name.to_owned()).chain(words).collect();
        words.join(" ")
    }

    pub(crate) fn run(&self) -> Result<(), SetupError> {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).stdin(Stdio::null());
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        let output = command.output().map_err(|error| SetupError::Io {
            path: self.program.clone(),
            error,
        })?;
        if output.status.success() {
            return Ok(());
        }
        let said = match output.stderr.is_empty() {
            true => output.stdout,
            false => output.stderr,
        };
        Err(SetupError::Failed {
            program: self.name.to_owned(),
            output: String::from_utf8_lossy(&said).trim().to_owned(),
        })
    }
}
