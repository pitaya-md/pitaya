use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
};

use language::tr;
use thiserror::Error;

use crate::{UpdateError, Version};

const REOPEN: &str = include_str!("reopen.sh");
const UNINSTALLER: &str = "Uninstall.exe";

/// An app that can take the place of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    /// `Pitaya.app` on macOS.
    Bundle(PathBuf),
    /// One file on Linux that holds the app.
    AppImage(PathBuf),
    /// `pitaya.exe` on Windows, where the installer put it.
    Program(PathBuf),
}

/// Why this copy of the app does not update itself.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Obstacle {
    #[error("{}", tr!("Pitaya can only update itself in the Applications folder"))]
    NotInApplications,
    #[error("{}", tr!("Pitaya has no permission to change {folder}", folder = .0.display()))]
    NoPermission(PathBuf),
    #[error("{}", tr!("This copy of Pitaya does not update itself"))]
    Foreign,
    #[error("{}", tr!("This version has no package for this computer"))]
    NoPackage,
}

/// What tells how the app was installed.
#[derive(Default)]
struct Surroundings {
    executable: PathBuf,
    home: Option<PathBuf>,
    /// The variables that an AppImage sets: its file, and where its content shows.
    app_image: Option<PathBuf>,
    app_folder: Option<PathBuf>,
}

impl Installation {
    pub fn of_this_app() -> Result<Self, Obstacle> {
        let executable = env::current_exe().and_then(dunce::canonicalize);
        let executable = executable.map_err(|error| {
            log::error!("the place of the app is not known: {error}");
            Obstacle::Foreign
        })?;
        Self::find(Surroundings {
            executable,
            home: env::home_dir(),
            app_image: env::var_os("APPIMAGE").map(PathBuf::from),
            app_folder: env::var_os("APPDIR").map(PathBuf::from),
        })
    }

    fn find(around: Surroundings) -> Result<Self, Obstacle> {
        if let Some(bundle) = bundle_of(&around.executable) {
            let own = around.home.map(|home| home.join("Applications"));
            let is_in = |folder: &Path| bundle.starts_with(folder);
            let is_installed =
                is_in(Path::new("/Applications")) || own.is_some_and(|it| is_in(&it));
            return if is_installed {
                Ok(Self::Bundle(bundle.to_owned()))
            } else {
                Err(Obstacle::NotInApplications)
            };
        }
        if around.executable.with_file_name(UNINSTALLER).is_file() {
            return Ok(Self::Program(around.executable));
        }
        // A program that an AppImage starts gets its variables too, and must not replace it.
        let is_inside = around
            .app_folder
            .and_then(|folder| folder.canonicalize().ok())
            .is_some_and(|folder| around.executable.starts_with(folder));
        let file = around.app_image.filter(|_| is_inside);
        let file = file.and_then(|file| file.canonicalize().ok());
        file.map(Self::AppImage).ok_or(Obstacle::Foreign)
    }

    pub(crate) fn app(&self) -> &Path {
        let (Self::Bundle(app) | Self::AppImage(app) | Self::Program(app)) = self;
        app
    }

    pub(crate) fn check_writable(&self) -> Result<(), Obstacle> {
        let app = self.app();
        let folder = app.parent().unwrap_or(app);
        let changed = match self {
            Self::Bundle(_) => vec![folder, app],
            Self::AppImage(_) | Self::Program(_) => vec![folder],
        };
        let locked = changed.into_iter().find(|path| !is_writable(path));
        locked.map_or(Ok(()), |path| Err(Obstacle::NoPermission(path.to_owned())))
    }

    /// Where a new version waits: next to the app, so that both are on one disk.
    pub(crate) fn waiting_place(&self, version: &Version) -> PathBuf {
        beside(self.app(), &format!(".{version}.update"))
    }

    /// Where the package goes. An AppImage is the app already, and an installer is only started.
    pub(crate) fn download_target(&self, folder: &Path, version: &Version) -> PathBuf {
        match self {
            Self::Bundle(_) => folder.join("package.zip"),
            Self::AppImage(_) | Self::Program(_) => self.waiting_place(version),
        }
    }

    /// Makes the new app complete in its [`waiting_place`](Self::waiting_place).
    pub(crate) fn unpack(&self, package: &Path, version: &Version) -> Result<(), UpdateError> {
        match self {
            Self::Bundle(bundle) => {
                let unpacked = beside(bundle, &format!(".{version}.update.part"));
                let place = self.waiting_place(version);
                for old in [&unpacked, &place] {
                    if old.exists() {
                        fs::remove_dir_all(old)?;
                    }
                }
                let paths = [package.as_os_str(), unpacked.as_os_str()];
                run(Command::new("/usr/bin/ditto")
                    .args(["-x", "-k"])
                    .args(paths))?;
                let new = bundle_in(&unpacked)
                    .ok_or_else(|| UpdateError::Package(tr!("it holds no app").to_string()))?;
                check_bundle(&new, bundle, version)?;
                fs::rename(new, place)?;
                fs::remove_dir_all(unpacked)?;
                Ok(fs::remove_file(package)?)
            }
            Self::AppImage(_) => Ok(make_executable(package)?),
            Self::Program(_) => Ok(()),
        }
    }

    /// Puts the new version into the place of this one. A bundle trades places with it, and the old
    /// one is removed at the next start, because it still runs. An installer waits for the end of this
    /// process, so whether it did its work shows at the next start.
    pub(crate) fn replace(&self, version: &Version, reopens: bool) -> io::Result<Replaced> {
        let new = self.waiting_place(version);
        match self {
            Self::Bundle(bundle) => trade_places(&new, bundle)?,
            Self::AppImage(file) => fs::rename(new, file)?,
            Self::Program(program) => {
                install_in(program.parent().unwrap_or(program), &new, reopens)?;
                return Ok(Replaced::Later);
            }
        }
        Ok(Replaced::Now)
    }

    /// Starts the app once this process has ended.
    pub(crate) fn reopen(&self) -> io::Result<()> {
        if let Self::Program(program) = self {
            // It waits by itself until this app has let go of its folder.
            Command::new(program).spawn()?;
            return Ok(());
        }
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", REOPEN, "pitaya-update"])
            .arg(process::id().to_string());
        if let Self::Bundle(_) = self {
            shell.arg("/usr/bin/open");
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut shell, 0);
        shell
            .arg(self.app())
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replaced {
    Now,
    /// Once this process has ended.
    Later,
}

/// `installer.nsi` says what the options mean. The folder comes last and never has quotes.
fn install_in(folder: &Path, installer: &Path, reopens: bool) -> io::Result<()> {
    let mut command = Command::new(installer);
    command.arg("/S");
    if reopens {
        command.arg("/REOPEN");
    }
    let mut target = OsString::from("/D=");
    target.push(folder);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut command, target);
    #[cfg(not(windows))]
    command.arg(target);
    command.spawn()?;
    Ok(())
}

/// The new app has to be a version of the one that runs, and to be able to start.
fn check_bundle(new: &Path, old: &Path, version: &Version) -> Result<(), UpdateError> {
    let expected = (read_info(old, "CFBundleIdentifier")?, version.to_string());
    let found = (
        read_info(new, "CFBundleIdentifier")?,
        read_info(new, "CFBundleShortVersionString")?,
    );
    if found != expected {
        let problem = {
            let (name, version) = found;
            tr!("it holds {name} {version}")
        };
        return Err(UpdateError::Package(problem));
    }
    let program = read_info(new, "CFBundleExecutable")?;
    if !new.join("Contents/MacOS").join(program).is_file() {
        return Err(UpdateError::Package(tr!("it is not complete").to_string()));
    }
    Ok(())
}

/// In one step where the disk can do that, as APFS does. On another disk there is a moment without an
/// app, and only a crash of the computer inside of it needs a person to rename the old one back.
fn trade_places(new: &Path, app: &Path) -> io::Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    {
        use rustix::{
            fs::{CWD, RenameFlags, renameat_with},
            io::Errno,
        };
        match renameat_with(CWD, new, CWD, app, RenameFlags::EXCHANGE) {
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
            traded => return Ok(traded?),
        }
    }
    trade_in_steps(new, app)
}

fn trade_in_steps(new: &Path, app: &Path) -> io::Result<()> {
    let mut old = OsString::from(new);
    old.push(".part");
    let old = PathBuf::from(old);
    fs::rename(app, &old)?;
    if let Err(error) = fs::rename(new, app) {
        fs::rename(&old, app)?;
        return Err(error);
    }
    Ok(())
}

/// The `.app` that a program inside of it belongs to.
fn bundle_of(executable: &Path) -> Option<&Path> {
    let folder = executable.parent()?;
    let bundle = folder.parent()?.parent()?;
    (folder.ends_with("Contents/MacOS") && is_bundle(bundle)).then_some(bundle)
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "app")
}

fn bundle_in(folder: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(folder).ok()?.filter_map(Result::ok);
    let mut paths = entries.map(|entry| entry.path());
    paths.find(|path| is_bundle(path))
}

/// A hidden file next to `app`, whose name starts with the name of the app.
fn beside(app: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(app.file_name().unwrap_or_default());
    name.push(end);
    app.with_file_name(name)
}

/// The version of something that an update left next to the app, by its name.
pub(crate) fn version_beside(app: &Path, name: &str) -> Option<Version> {
    let start = beside(app, ".");
    let rest = name.strip_prefix(start.file_name()?.to_str()?)?;
    let rest = rest.strip_suffix(".part").unwrap_or(rest);
    rest.strip_suffix(".update")?.parse().ok()
}

fn read_info(bundle: &Path, key: &str) -> Result<String, UpdateError> {
    let info = bundle.join("Contents/Info.plist");
    let mut plutil = Command::new("/usr/bin/plutil");
    plutil.args(["-extract", key, "raw", "-o", "-"]).arg(info);
    Ok(run(&mut plutil)?.trim().to_owned())
}

fn run(command: &mut Command) -> Result<String, UpdateError> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let problem = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(UpdateError::Package(problem))
}

#[cfg(unix)]
fn is_writable(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_ok()
}

#[cfg(not(unix))]
fn is_writable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| !metadata.permissions().readonly())
}

#[cfg(unix)]
fn make_executable(file: &Path) -> io::Result<()> {
    fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
#[allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn only_an_app_in_its_own_place_replaces_itself() {
        let around = |executable: &str| Surroundings {
            executable: executable.into(),
            home: Some("/Users/ana".into()),
            ..Surroundings::default()
        };
        for bundle in [
            "/Applications/Pitaya.app",
            "/Users/ana/Applications/Pitaya.app",
        ] {
            let found = Installation::find(around(&format!("{bundle}/Contents/MacOS/pitaya")));
            assert_eq!(found, Ok(Installation::Bundle(bundle.into())));
        }
        let elsewhere = "/Users/ana/Downloads/Pitaya.app/Contents/MacOS/pitaya";
        let found = Installation::find(around(elsewhere));
        assert_eq!(found, Err(Obstacle::NotInApplications));
        let found = Installation::find(around("/usr/bin/pitaya"));
        assert_eq!(found, Err(Obstacle::Foreign));

        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let program = folder.join("Programs/Pitaya/pitaya.exe");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        let found = Installation::find(around(program.to_str().unwrap()));
        assert_eq!(found, Err(Obstacle::Foreign));
        fs::write(program.with_file_name(UNINSTALLER), "").unwrap();
        let found = Installation::find(around(program.to_str().unwrap()));
        assert_eq!(found, Ok(Installation::Program(program)));

        let (image, content) = (folder.join("Pitaya.AppImage"), folder.join("content"));
        fs::write(&image, "").unwrap();
        fs::create_dir(&content).unwrap();
        let started_from = |executable: PathBuf| Surroundings {
            executable,
            app_image: Some(image.clone()),
            app_folder: Some(content.clone()),
            home: None,
        };
        let found = Installation::find(started_from(content.join("usr/bin/pitaya")));
        assert_eq!(found, Ok(Installation::AppImage(image.clone())));
        let found = Installation::find(started_from("/usr/bin/pitaya".into()));
        assert_eq!(found, Err(Obstacle::Foreign));
    }

    #[test]
    fn a_new_bundle_trades_places_with_the_old_one() {
        for trade in [trade_places, trade_in_steps] {
            let folder = tempfile::tempdir().unwrap();
            let app = folder.path().join("Pitaya.app");
            let version = "1.3.0".parse().unwrap();
            let new = Installation::Bundle(app.clone()).waiting_place(&version);
            assert!(trade(&new, &app).is_err());
            fs::create_dir(&app).unwrap();
            fs::write(app.join("version"), "old").unwrap();
            assert!(trade(&new, &app).is_err());
            assert_eq!(fs::read(app.join("version")).unwrap(), b"old");

            fs::create_dir(&new).unwrap();
            fs::write(new.join("version"), "new").unwrap();
            trade(&new, &app).unwrap();
            assert_eq!(fs::read(app.join("version")).unwrap(), b"new");
        }
    }
}
