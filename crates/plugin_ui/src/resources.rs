use std::sync::Arc;

use dom_view::{ImageState, Resources};
use gpui::{App, Resource, Window};
use percent_encoding::percent_decode_str;
use picture_limits::PictureLoader;
use plugin_host::{Permission, Permissions, PluginId, VaultPath};
use ui::IconName;

use crate::files::Files;

/// The pictures that one plugin shows. Those of the vault have an address that starts with
/// `app://pitaya.local/vault/`, as `Vault.getResourcePath` gives it.
///
/// A plugin chooses the address, so a picture reaches no further than the plugin itself does.
pub(crate) struct PluginResources {
    files: Arc<Files>,
    plugin: PluginId,
    granted: Permissions,
}

const VAULT: &str = "app://pitaya.local/vault/";

impl PluginResources {
    pub(crate) fn new(files: Arc<Files>, plugin: PluginId, granted: Permissions) -> Self {
        Self {
            files,
            plugin,
            granted,
        }
    }

    fn resource(&self, source: &str) -> Option<Resource> {
        if let Some(path) = source.strip_prefix(VAULT) {
            let path = path.split(['?', '#']).next().unwrap_or_default();
            let path = percent_decode_str(path).decode_utf8().ok()?;
            let path = VaultPath::parse(&path).ok()?;
            let is_open = self.granted.contains(Permission::VaultRead);
            if !is_open || !path.is_open_to(&self.plugin) {
                return None;
            }
            return Some(Resource::Path(self.files.location(&path).ok()?.into()));
        }
        let is_web = source.starts_with("https://") || source.starts_with("http://");
        let is_allowed = is_web && self.granted.contains(Permission::Network);
        is_allowed.then(|| Resource::Uri(source.to_owned().into()))
    }
}

impl Resources for PluginResources {
    fn image(&self, source: &str, window: &mut Window, cx: &mut App) -> ImageState {
        let Some(resource) = self.resource(source) else {
            log::debug!("plugin {} may not show the picture {source}", self.plugin);
            return ImageState::Missing;
        };
        match window.use_asset::<PictureLoader>(&resource, cx) {
            Some(Ok(image)) => ImageState::Loaded(image),
            Some(Err(error)) => {
                log::debug!("a picture of a plugin cannot be shown: {error:?}");
                ImageState::Missing
            }
            None => ImageState::Loading,
        }
    }

    /// The icons that the app has itself, which are some of those that plugins use.
    fn icon(&self, name: &str) -> Option<Arc<[u8]>> {
        let icon = IconName::from_lucide(name)?;
        Some(icon.svg().as_bytes().into())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vault::Vault;

    use super::*;

    #[test]
    fn a_picture_reaches_no_further_than_the_plugin() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.png"), "").unwrap();
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("own.png"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), folder.path().join("link")).unwrap();
        let (vault, _events) = Vault::open_unwatched(folder.path()).unwrap();
        let files = Arc::new(Files::new(vault));
        let plugin = PluginId::parse("maps").unwrap();
        let shows = |granted: &[Permission], source: &str| {
            let granted = granted.iter().copied().collect();
            let resources = PluginResources::new(files.clone(), plugin.clone(), granted);
            resources.resource(source).is_some()
        };

        let web = "https://example.com/?text=secret";
        assert!(shows(&[Permission::Network], web));
        assert!(!shows(&[Permission::VaultRead], web));

        let own = "app://pitaya.local/vault/own.png?1";
        assert!(shows(&[Permission::VaultRead], own));
        assert!(!shows(&[Permission::Network], own));
        for hidden in ["link/secret.png", ".pitaya/plugins/other/a.png", "../a.png"] {
            let source = format!("{VAULT}{hidden}");
            assert!(!shows(&[Permission::VaultRead], &source), "{hidden}");
        }
    }
}
