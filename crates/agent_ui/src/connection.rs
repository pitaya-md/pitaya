use std::{
    env,
    path::{Path, PathBuf},
};

use agent_setup::{Places, Server};
use gpui::Global;
use memory::AgentId;

/// How an agent starts this app to reach a vault.
#[derive(Clone, Debug)]
pub struct AgentProgram {
    path: PathBuf,
    /// Set when it is not the usual one of the app.
    data_dir: Option<PathBuf>,
    places: Places,
}

impl Global for AgentProgram {}

impl AgentProgram {
    /// This app. Nothing when the system does not say where it is.
    pub fn this_app(data_dir: Option<PathBuf>) -> Option<Self> {
        let image = env::var_os("APPIMAGE").map(PathBuf::from);
        let path = image.or_else(|| env::current_exe().ok())?;
        Some(Self {
            path,
            data_dir,
            places: Places::of_this_person()?,
        })
    }

    /// Looks for agents somewhere else than where this person has them.
    #[must_use]
    pub fn with_places(mut self, places: Places) -> Self {
        self.places = places;
        self
    }

    pub(crate) fn places(&self) -> &Places {
        &self.places
    }

    /// How this agent starts the app for this vault, and where its settings are.
    pub(crate) fn setup(&self, agent: &AgentId, vault: &Path) -> Option<(Server, Places)> {
        Some((self.server(agent, vault)?, self.places.clone()))
    }

    /// Nothing for a folder that no text can name.
    fn server(&self, agent: &AgentId, vault: &Path) -> Option<Server> {
        let text = |path: &Path| path.to_str().map(str::to_owned);
        let vault = text(vault)?;
        let name = server_name(&vault);
        let arguments = ["mcp", "--agent", agent.as_str(), "--vault", &vault];
        let mut arguments = arguments.map(str::to_owned).to_vec();
        if let Some(folder) = &self.data_dir {
            arguments.extend(["--data-dir".to_owned(), text(folder)?]);
        }
        Some(Server {
            name,
            command: text(&self.path)?,
            arguments,
        })
    }
}

/// Names of servers have letters, digits and hyphens only. The end comes from the whole path, so that
/// two folders with one name do not take the place of each other in the agent.
fn server_name(vault: &str) -> String {
    let folder = Path::new(vault)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let words = folder.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    let words = words.map(str::to_ascii_lowercase);
    let hash = blake3::hash(vault.as_bytes()).to_hex();
    let words: Vec<_> = std::iter::once("pitaya".to_owned())
        .chain(words)
        .chain([hash[..8].to_owned()])
        .collect();
    words.join("-")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn two_vaults_have_two_names() {
        let names = ["/a/Notes", "/b/Notes", "/a/日記", "/a/メモ"].map(server_name);
        let different: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(different.len(), names.len(), "{names:?}");
    }
}
