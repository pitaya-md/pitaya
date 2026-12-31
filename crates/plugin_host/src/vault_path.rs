use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

const CONFIG_DIR: &str = ".pitaya";
const PLUGINS_DIR: &str = "plugins";

/// A path below the vault's root, with `/` between its parts. The root itself is empty.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct VaultPath(Box<str>);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InvalidPath {
    #[error("the path \"{0}\" leaves the vault")]
    Escapes(String),
    #[error("the path \"{0}\" is absolute")]
    Absolute(String),
    #[error("the path has a character that no vault path may hold")]
    Character,
}

impl VaultPath {
    pub fn root() -> Self {
        Self("".into())
    }

    pub fn parse(path: &str) -> Result<Self, InvalidPath> {
        if path.contains(['\0', '\\']) || (cfg!(windows) && path.contains(':')) {
            return Err(InvalidPath::Character);
        }
        if path == "/" {
            return Ok(Self::root());
        }
        if path.starts_with('/') {
            return Err(InvalidPath::Absolute(path.to_owned()));
        }
        let mut parts = Vec::new();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(InvalidPath::Escapes(path.to_owned())),
                part => parts.push(part),
            }
        }
        Ok(Self(parts.join("/").into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or_default()
    }

    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        Some(match self.0.rsplit_once('/') {
            Some((parent, _)) => Self(parent.into()),
            None => Self::root(),
        })
    }

    pub fn join(&self, relative: &str) -> Result<Self, InvalidPath> {
        let relative = Self::parse(relative)?;
        if self.is_root() || relative.is_root() {
            return Ok(if self.is_root() {
                relative
            } else {
                self.clone()
            });
        }
        Ok(Self(format!("{self}/{relative}").into()))
    }

    pub fn starts_with(&self, folder: &Self) -> bool {
        folder.is_root()
            || self
                .0
                .strip_prefix(&*folder.0)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// Whether the path is in Pitaya's folder or among Obsidian's plugins, where the code and data
    /// of plugins are. The rest of Obsidian's folder is open, because plugins keep files there.
    pub fn is_config(&self) -> bool {
        let mut names = self.0.split('/').map(folded);
        let first = names.next().unwrap_or_default();
        match first.as_str() {
            ".PITAYA" => true,
            ".OBSIDIAN" => names.next().is_none_or(|second| second == "PLUGINS"),
            _ => false,
        }
    }

    /// Whether git runs what is there, or finds there what it runs: hooks, and the settings that
    /// name programs or another repository.
    pub fn is_run_by_git(&self) -> bool {
        self.after_git().any(|names| match &*names {
            [name, ..] if is_run(name) => true,
            [modules, inner @ ..] if modules == "MODULES" => inner.iter().any(|name| is_run(name)),
            [worktrees, _, name, ..] if worktrees == "WORKTREES" => is_run(name),
            _ => false,
        })
    }

    /// Whether the path ends with `.git`, which is a repository or a file that names one.
    pub fn is_repository(&self) -> bool {
        is_git(&folded(self.name()))
    }

    /// Whether a folder that moves here can bring something with it that git runs.
    pub fn can_become_run_by_git(&self) -> bool {
        self.is_repository()
            || self.is_run_by_git()
            || self
                .after_git()
                .any(|names| matches!(&*names[0], "MODULES" | "WORKTREES"))
    }

    /// What comes after each `.git` in the path, if anything does.
    fn after_git(&self) -> impl Iterator<Item = Vec<String>> {
        let names: Vec<_> = self.0.split('/').map(folded).collect();
        (1..names.len())
            .filter(|index| is_git(&names[index - 1]))
            .map(|index| names[index..].to_vec())
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// Whether a plugin may know the path at all. It has one folder of its own among the config.
    pub fn is_open_to(&self, plugin: &PluginId) -> bool {
        !self.is_config() || self.starts_with(&plugin.folder())
    }
}

/// One form for all spellings that reach the same file where the file system ignores case, trailing
/// dots or invisible characters.
fn folded(name: &str) -> String {
    let visible = name.chars().filter(|character| !is_ignorable(*character));
    // Upper case also folds the letters outside ASCII that a disk takes for ASCII ones.
    let mut folded: String = visible.flat_map(char::to_uppercase).collect();
    folded.truncate(folded.trim_end_matches(['.', ' ']).len());
    folded
}

/// `GIT~1` is another name of `.git` on Windows.
fn is_git(folded: &str) -> bool {
    folded == ".GIT" || folded.starts_with("GIT~")
}

fn is_run(folded: &str) -> bool {
    matches!(folded, "HOOKS" | "CONFIG" | "CONFIG.WORKTREE" | "COMMONDIR")
}

/// The characters that HFS+ leaves out when it compares names.
fn is_ignorable(character: char) -> bool {
    matches!(
        character,
        '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{206a}'..='\u{206f}'
            | '\u{feff}'
    )
}

impl fmt::Display for VaultPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for VaultPath {
    type Error = InvalidPath;

    fn try_from(path: String) -> Result<Self, InvalidPath> {
        Self::parse(&path)
    }
}

impl From<VaultPath> for String {
    fn from(path: VaultPath) -> Self {
        path.0.into()
    }
}

/// A plugin id that is safe as a folder name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(Box<str>);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("\"{0}\" is not a valid plugin id")]
pub struct InvalidPluginId(String);

impl PluginId {
    pub fn parse(id: &str) -> Result<Self, InvalidPluginId> {
        let valid = !id.is_empty()
            && !id.starts_with('.')
            && id
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character));
        if valid {
            Ok(Self(id.into()))
        } else {
            Err(InvalidPluginId(id.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The folder that holds the plugin's bundle, settings and data.
    pub fn folder(&self) -> VaultPath {
        VaultPath(format!("{CONFIG_DIR}/{PLUGINS_DIR}/{self}").into())
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for PluginId {
    type Error = InvalidPluginId;

    fn try_from(id: String) -> Result<Self, InvalidPluginId> {
        Self::parse(&id)
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> Self {
        id.0.into()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn paths_stay_inside_the_vault() {
        assert_eq!(VaultPath::parse("/").unwrap(), VaultPath::root());
        assert_eq!(VaultPath::parse("./a//b/.").unwrap().as_str(), "a/b");
        for path in ["../a", "a/../../b", "a/..", ".."] {
            assert!(matches!(
                VaultPath::parse(path),
                Err(InvalidPath::Escapes(_))
            ));
        }
        assert!(matches!(
            VaultPath::parse("/etc/passwd"),
            Err(InvalidPath::Absolute(_))
        ));
        assert_eq!(VaultPath::parse("a\\..\\b"), Err(InvalidPath::Character));
        assert_eq!(VaultPath::parse("a\0"), Err(InvalidPath::Character));
    }

    #[test]
    fn the_config_folder_is_known_by_every_spelling() {
        for path in [
            ".pitaya",
            ".PITAYA/x",
            "./.Pitaya/x",
            ".pitaya./x",
            ".pitaya ",
            ".PITAYA/plugins/other/main.js",
            ".pitaya/plugin-data/other/storage.json",
            ".Obsidian/plugins/other/main.js",
            ".ob\u{17f}idian/PLUGIN\u{17f}/other/main.js",
            ".obsidian",
            ".pi\u{200c}taya/local.json",
        ] {
            assert!(VaultPath::parse(path).unwrap().is_config(), "{path}");
        }
        for path in ["pitaya", ".pitayas/x", "a/.pitaya", ".obsidian/icons/x", ""] {
            assert!(!VaultPath::parse(path).unwrap().is_config(), "{path}");
        }
    }

    #[test]
    fn what_git_runs_is_known_in_every_repository() {
        for path in [
            ".git/hooks/post-commit",
            ".git/config",
            "notes/.GIT/Hooks",
            ".git/config.worktree",
            ".g\u{200c}it/commondir",
            ".git/modules/a/b/hooks/x",
            ".git/modules/a/config",
            ".git/worktrees/a/commondir",
        ] {
            assert!(VaultPath::parse(path).unwrap().is_run_by_git(), "{path}");
        }
        for path in [
            ".git",
            ".git/index",
            ".git/refs/heads/config",
            "hooks/x",
            "config",
            "git/hooks",
        ] {
            assert!(!VaultPath::parse(path).unwrap().is_run_by_git(), "{path}");
        }
        for path in [".git", "a/.Git", ".git/modules/a", ".git/worktrees"] {
            let path = VaultPath::parse(path).unwrap();
            assert!(path.can_become_run_by_git(), "{path}");
        }
        assert!(
            !VaultPath::parse(".git/objects")
                .unwrap()
                .can_become_run_by_git()
        );
    }

    #[test]
    fn a_folder_contains_only_its_own_paths() {
        let folder = PluginId::parse("tasks").unwrap().folder();
        assert!(folder.join("data.json").unwrap().starts_with(&folder));
        let sibling = VaultPath::parse(".pitaya/plugins/tasks-two/data.json").unwrap();
        assert!(!sibling.starts_with(&folder));
    }

    #[test]
    fn plugin_ids_are_folder_names() {
        assert!(PluginId::parse("obsidian-tasks-plugin").is_ok());
        for id in ["", "..", ".hidden", "a/b", "a b"] {
            assert!(PluginId::parse(id).is_err(), "{id}");
        }
    }
}
