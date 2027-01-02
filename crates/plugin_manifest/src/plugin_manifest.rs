//! What a plugin says about itself: its manifest, its id and its permissions.

mod permission;
mod plugin_id;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use permission::{Permission, Permissions};
pub use plugin_id::{InvalidPluginId, PluginId};

language::translations!();

/// What a plugin says about itself: `pitaya.json`, or the `manifest.json` of one for Obsidian. What
/// only Obsidian knows stays in `other`, so that the plugin finds it there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: PluginId,
    pub name: String,
    pub version: String,
    /// The oldest version of Pitaya that can run it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    /// The file with the code. Obsidian plugins do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    /// The file with the stylesheet. Obsidian plugins do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub styles: Option<String>,
    #[serde(default)]
    pub is_desktop_only: bool,
    /// Only Pitaya plugins declare permissions.
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Manifest {
    pub const FILE: &str = "pitaya.json";

    /// The path of the code in the folder of the plugin.
    pub fn main_file(&self) -> &str {
        self.main.as_deref().unwrap_or("main.js")
    }
}
