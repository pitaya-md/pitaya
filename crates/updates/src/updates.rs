//! New versions of the app: which one there is, whether its maker signed it, the download, and the
//! way into the place of the version that runs. All of it blocks, so call it from the background.
//!
//! A release has a manifest and an Ed25519 signature of its bytes. The manifest names the package of
//! each platform with its size and digest, so nothing that the signature does not cover gets
//! installed, whatever a server sends.

mod download;
mod installation;
mod source;
mod staging;
mod version;
mod web;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use language::tr;
use settings::UpdateChannel;
use thiserror::Error;

pub use installation::{Installation, Obstacle};
pub use source::{Source, SourceError, Update};
pub use version::{NotAVersion, Version};
pub use web::{Answer, HttpWeb, Web, WebError};

use installation::Replaced;
use staging::{Staging, Turn};

language::translations!();

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error(transparent)]
    Web(#[from] WebError),
    #[error("{}", tr!("No version was released yet"))]
    NoRelease,
    #[error("{}", tr!("The signature of the new version is not genuine, so it was not used"))]
    Signature,
    #[error("{}", tr!("The description of the new version is wrong: {reason}", reason = .0))]
    Manifest(String),
    #[error("{}", tr!("The download is damaged. Try again"))]
    Damaged,
    #[error("{}", tr!("Another copy of Pitaya is installing a version already"))]
    Busy,
    #[error(transparent)]
    Blocked(#[from] Obstacle),
    #[error("{}", tr!("The new version cannot be used: {reason}", reason = .0))]
    Package(String),
    #[error("{}", tr!("The files of the new version cannot be written: {error}", error = .0))]
    Io(#[from] io::Error),
}

pub struct Updates {
    source: Source,
    web: Arc<dyn Web>,
    staging: Result<Arc<Staging>, Obstacle>,
    current: Version,
    /// Holds the last version that the person heard of.
    announced: PathBuf,
}

impl Updates {
    /// The files of the updates go into a folder of their own in `folder`.
    pub fn new(
        source: Source,
        web: Arc<dyn Web>,
        installation: Result<Installation, Obstacle>,
        folder: &Path,
        current: Version,
    ) -> Self {
        Self {
            source,
            web,
            staging: installation.map(|it| Arc::new(Staging::new(folder, it))),
            current,
            announced: folder.join("updates").join("announced"),
        }
    }

    pub fn current(&self) -> &Version {
        &self.current
    }

    /// The latest version, when it is newer than this one. A beta version looks for beta versions,
    /// because the latest finished one is often older than itself.
    pub fn check(&self, channel: UpdateChannel) -> Result<Option<Update>, UpdateError> {
        let channel = if self.current.is_beta() {
            UpdateChannel::Beta
        } else {
            channel
        };
        let update = self.source.latest(channel, &*self.web)?;
        let update = Some(update).filter(|update| update.version > self.current);
        self.clean_up(update.as_ref().map(|update| &update.version));
        Ok(update)
    }

    /// Why a person has to install this version by hand, from its page.
    pub fn obstacle(&self, update: &Update) -> Option<Obstacle> {
        match &self.staging {
            Err(obstacle) => Some(obstacle.clone()),
            Ok(_) if update.package.is_none() => Some(Obstacle::NoPackage),
            Ok(staging) => staging.installation.check_writable().err(),
        }
    }

    /// Downloads and unpacks a version, and touches nothing of the app that runs. `progress` gets
    /// the bytes that are there and how many there will be. After a failure, the next call goes on
    /// where this one stopped.
    pub fn prepare(
        &self,
        update: &Update,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<Ready, UpdateError> {
        let staging = self.staging.as_ref().map_err(Clone::clone)?;
        let installation = &staging.installation;
        installation.check_writable()?;
        let package = update.package.as_ref().ok_or(Obstacle::NoPackage)?;
        let version = &update.version;
        let turn = staging.take_turn()?;
        if !staging.is_prepared(version, package) {
            let target = installation.download_target(&staging.folder(version)?, version);
            let progress = &mut |bytes| progress(bytes, package.size);
            download::download(package, &target, &*self.web, progress)?;
            installation.unpack(&target, version)?;
            staging.keep_notes(version, &update.notes)?;
            staging.mark_prepared(version, package)?;
        }
        Ok(Ready {
            staging: staging.clone(),
            version: version.clone(),
            _turn: turn,
        })
    }

    /// Whether the person has not heard of this version yet. Says so only once, also after a restart.
    pub fn take_announcement(&self, version: &Version) -> io::Result<bool> {
        let version = version.to_string();
        match fs::read_to_string(&self.announced) {
            Ok(last) if last == version => return Ok(false),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        if let Some(folder) = self.announced.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.announced, version)?;
        Ok(true)
    }

    /// Call it once when the app starts. Removes what earlier versions left, except a download of a
    /// newer version than this one.
    pub fn start(&self) -> Start {
        let Ok(staging) = &self.staging else {
            return Start::default();
        };
        let turn = match staging.take_turn() {
            Ok(turn) => turn,
            Err(error) => {
                log::warn!("old updates stay: {error}");
                return Start::default();
            }
        };
        let next = staging.newest_after(&self.current);
        let start = Start {
            notes: staging.notes(&self.current),
            failure: next
                .as_ref()
                .and_then(|next| Some((next.clone(), staging.failure(next)?))),
        };
        staging.clean_up(next.as_ref(), &turn);
        start
    }

    fn clean_up(&self, kept: Option<&Version>) {
        let Ok(staging) = &self.staging else {
            return;
        };
        match staging.take_turn() {
            Ok(turn) => staging.clean_up(kept, &turn),
            Err(UpdateError::Busy) => {}
            Err(error) => log::warn!("old updates stay: {error}"),
        }
    }
}

/// What the last run of the app left to say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// The notes of this version, when it came as an update and runs for the first time.
    pub notes: Option<String>,
    /// The version that could not take the place of this one, and why.
    pub failure: Option<(Version, String)>,
}

/// A version that only has to take its place. While it is there, no other process changes the app.
pub struct Ready {
    staging: Arc<Staging>,
    version: Version,
    _turn: Turn,
}

impl Ready {
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// Puts the version into the place of the one that runs. Call it as the last thing before the app
    /// ends. With `reopens`, the app starts right after that, in the old version after a failure. The
    /// next [`Updates::start`] tells about the failure.
    pub fn install(self, reopens: bool) -> Result<(), UpdateError> {
        let staging = &self.staging;
        let replaced = staging
            .unmark_prepared(&self.version)
            .and_then(|()| staging.installation.replace(&self.version, reopens));
        match &replaced {
            Ok(Replaced::Now) => {}
            // The new version removes this. The old one finds it when the installer did not finish.
            Ok(Replaced::Later) => {
                staging
                    .keep_failure(&self.version, tr!("The installer did not finish").as_str())?;
                return Ok(());
            }
            Err(error) => staging.keep_failure(&self.version, &error.to_string())?,
        }
        if reopens {
            staging.installation.reopen()?;
        }
        replaced?;
        Ok(())
    }
}
