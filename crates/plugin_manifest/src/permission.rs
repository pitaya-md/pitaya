use std::{fmt, ops::BitOr};

use language::{Text, tr};
use serde::{Deserialize, Serialize};

/// Something a plugin may do to the vault, the editor or the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "vault:read")]
    VaultRead,
    #[serde(rename = "vault:write")]
    VaultWrite,
    #[serde(rename = "vault:delete")]
    VaultDelete,
    #[serde(rename = "vault:watch")]
    VaultWatch,
    #[serde(rename = "editor:read")]
    EditorRead,
    #[serde(rename = "editor:write")]
    EditorWrite,
    #[serde(rename = "workspace:tabs")]
    WorkspaceTabs,
    #[serde(rename = "theme:read")]
    ThemeRead,
    #[serde(rename = "bookmarks:read")]
    BookmarksRead,
    #[serde(rename = "bookmarks:write")]
    BookmarksWrite,
    #[serde(rename = "data")]
    Data,
    #[serde(rename = "notifications")]
    Notifications,
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "clipboard")]
    Clipboard,
    #[serde(rename = "external")]
    External,
    #[serde(rename = "secrets")]
    Secrets,
    /// The ids of the other enabled plugins.
    #[serde(rename = "plugins:read")]
    PluginsRead,
    /// More threads for the plugin's own code.
    #[serde(rename = "workers")]
    Workers,
}

impl Permission {
    pub const ALL: [Self; 18] = [
        Self::VaultRead,
        Self::VaultWrite,
        Self::VaultDelete,
        Self::VaultWatch,
        Self::EditorRead,
        Self::EditorWrite,
        Self::WorkspaceTabs,
        Self::ThemeRead,
        Self::BookmarksRead,
        Self::BookmarksWrite,
        Self::Data,
        Self::Notifications,
        Self::Network,
        Self::Clipboard,
        Self::External,
        Self::Secrets,
        Self::PluginsRead,
        Self::Workers,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::VaultRead => "vault:read",
            Self::VaultWrite => "vault:write",
            Self::VaultDelete => "vault:delete",
            Self::VaultWatch => "vault:watch",
            Self::EditorRead => "editor:read",
            Self::EditorWrite => "editor:write",
            Self::WorkspaceTabs => "workspace:tabs",
            Self::ThemeRead => "theme:read",
            Self::BookmarksRead => "bookmarks:read",
            Self::BookmarksWrite => "bookmarks:write",
            Self::Data => "data",
            Self::Notifications => "notifications",
            Self::Network => "network",
            Self::Clipboard => "clipboard",
            Self::External => "external",
            Self::Secrets => "secrets",
            Self::PluginsRead => "plugins:read",
            Self::Workers => "workers",
        }
    }

    /// What it lets a plugin do, for a person to read.
    pub const fn words(self) -> Text {
        match self {
            Self::VaultRead => tr!("Read vault files"),
            Self::VaultWrite => tr!("Write vault files"),
            Self::VaultDelete => tr!("Delete vault files"),
            Self::VaultWatch => tr!("Watch vault changes"),
            Self::EditorRead => tr!("Read active editor"),
            Self::EditorWrite => tr!("Write editor content"),
            Self::WorkspaceTabs => tr!("Open workspace tabs"),
            Self::ThemeRead => tr!("Read active theme"),
            Self::BookmarksRead => tr!("Read bookmarks"),
            Self::BookmarksWrite => tr!("Update bookmarks"),
            Self::Data => tr!("Store plugin data"),
            Self::Notifications => tr!("Send notifications"),
            Self::Network => tr!("Use the network"),
            Self::Clipboard => tr!("Use the clipboard"),
            Self::External => tr!("Open links in other apps"),
            Self::Secrets => tr!("Store secrets of its own"),
            Self::PluginsRead => tr!("See which other plugins are on"),
            Self::Workers => tr!("Run its own code in the background"),
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// What the user granted to a plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions(u32);

impl Permissions {
    pub const NONE: Self = Self(0);

    /// Obsidian plugins declare no permissions, so enabling one grants everything.
    pub const fn all() -> Self {
        Self((1 << Permission::ALL.len()) - 1)
    }

    pub const fn contains(self, permission: Permission) -> bool {
        self.0 & (1 << permission as u16) != 0
    }

    pub fn missing_from(self, granted: Self) -> impl Iterator<Item = Permission> {
        Permission::ALL
            .into_iter()
            .filter(move |&permission| self.contains(permission) && !granted.contains(permission))
    }
}

impl From<Permission> for Permissions {
    fn from(permission: Permission) -> Self {
        Self(1 << permission as u16)
    }
}

impl BitOr for Permissions {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl FromIterator<Permission> for Permissions {
    fn from_iter<I: IntoIterator<Item = Permission>>(permissions: I) -> Self {
        permissions
            .into_iter()
            .fold(Self::NONE, |set, permission| set | permission.into())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_set_holds_exactly_what_was_granted() {
        let set: Permissions = [Permission::VaultRead, Permission::External]
            .into_iter()
            .collect();
        for permission in Permission::ALL {
            assert_eq!(
                set.contains(permission),
                matches!(permission, Permission::VaultRead | Permission::External)
            );
            assert!(Permissions::all().contains(permission));
        }
    }

    #[test]
    fn names_match_the_manifest_spelling() {
        for permission in Permission::ALL {
            let json = serde_json::to_string(&permission).unwrap();
            assert_eq!(json, format!("\"{permission}\""));
        }
    }
}
