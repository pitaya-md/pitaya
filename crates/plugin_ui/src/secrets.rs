//! Where the keys and passwords are that plugins ask to keep.

use std::sync::Arc;

use gpui::Global;
use secrets::{Keychain, SecretStore, services};

/// Where secrets are kept. Tests set their own before [`init`](crate::init).
#[derive(Clone)]
pub struct SecretKeeper(pub Arc<dyn SecretStore>);

impl Global for SecretKeeper {}

impl SecretKeeper {
    pub(crate) fn of_the_system() -> Self {
        Self(Arc::new(Keychain::new(services::PLUGINS)))
    }
}
