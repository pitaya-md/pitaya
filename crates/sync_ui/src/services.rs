use std::{env, sync::Arc};

use gpui::{App, Global, SharedString};
use secrets::{Keychain, SecretStore, services};
use sync_client::{Clock, DeviceInfo, HttpTransport, ServerUrl, SystemClock, Transport};
use sync_engine::link::Server;

const USER_AGENT: &str = concat!("Pitaya/", env!("CARGO_PKG_VERSION"));

/// What sync needs from outside. Tests set their own before [`init`](crate::init).
#[derive(Clone)]
pub struct SyncServices {
    /// Without it, people can only use a server of their own.
    pub official: Option<ServerUrl>,
    /// The page where people choose a plan of the official server.
    pub plans: Option<SharedString>,
    pub device: DeviceInfo,
    pub transport: Arc<dyn Transport>,
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
}

impl Global for SyncServices {}

impl SyncServices {
    /// The real network and keychain. The addresses of the official server and of its plans are
    /// settings of the build, because they change with the name of the project.
    pub fn of_the_system() -> Self {
        let official = option_env!("PITAYA_SYNC_SERVER").and_then(|address| {
            let parsed = address.parse();
            if let Err(error) = &parsed {
                log::error!("PITAYA_SYNC_SERVER of this build cannot be used: {error}");
            }
            parsed.ok()
        });
        Self {
            official,
            plans: option_env!("PITAYA_PLANS_PAGE").map(Into::into),
            device: DeviceInfo {
                name: computer_name(),
                kind: env::consts::OS.to_owned(),
            },
            transport: Arc::new(HttpTransport::new(USER_AGENT)),
            secrets: Arc::new(Keychain::new(services::SYNC)),
            clock: Arc::new(SystemClock),
        }
    }
}

/// How a vault names the server at an address.
pub(crate) fn server_at(url: &ServerUrl, cx: &App) -> Server {
    match cx.global::<SyncServices>().official.as_ref() == Some(url) {
        true => Server::Official,
        false => Server::SelfHosted(url.clone()),
    }
}

/// What tells the person's computers apart in the list of devices.
fn computer_name() -> String {
    #[cfg(unix)]
    let name = rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned();
    #[cfg(not(unix))]
    let name = env::var("COMPUTERNAME").unwrap_or_default();
    match name.trim_end_matches(".local") {
        "" => "Computer".to_owned(),
        name => name.to_owned(),
    }
}
