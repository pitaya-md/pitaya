use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Where programs and their settings are for this person.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub home: PathBuf,
    /// The folder where apps keep their settings.
    pub settings: PathBuf,
    /// Where programs are looked for, in this order.
    pub programs: Vec<PathBuf>,
    pub codex: PathBuf,
    /// The settings file of Claude Code.
    pub claude_code: PathBuf,
}

impl Places {
    /// Nothing when the person has no home folder.
    pub fn of_this_person() -> Option<Self> {
        let home = env::home_dir().filter(|home| home.is_absolute())?;
        let folder = |name: &str| {
            let folder = env::var_os(name).map(PathBuf::from);
            folder.filter(|folder| folder.is_absolute())
        };
        let settings = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else if cfg!(windows) {
            folder("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"))
        } else {
            folder("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"))
        };
        let path = env::var_os("PATH").unwrap_or_default();
        let mut programs: Vec<_> = env::split_paths(&path)
            .filter(|folder| folder.is_absolute())
            .collect();
        // An app that the desktop starts does not get the path of the person's terminal.
        programs.extend([".local/bin", ".claude/local"].map(|folder| home.join(folder)));
        if cfg!(unix) {
            programs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        let claude = folder("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.clone());
        Some(Self {
            codex: folder("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
            claude_code: claude.join(".claude.json"),
            home,
            settings,
            programs,
        })
    }

    /// The `pitaya` command that can recall a memory. The desktop app has the same name and does not.
    pub fn cli(&self) -> Option<PathBuf> {
        let file = format!("pitaya{}", env::consts::EXE_SUFFIX);
        self.programs
            .iter()
            .map(|folder| folder.join(&file))
            .find(|path| is_program(path) && cli_help(path))
    }

    pub(crate) fn program(&self, name: &str) -> Option<PathBuf> {
        let file = format!("{name}{}", env::consts::EXE_SUFFIX);
        let files = self.programs.iter().map(|folder| folder.join(&file));
        files.into_iter().find(|path| is_program(path))
    }

    /// The path for a program that starts others, such as a script that needs `node`.
    pub(crate) fn path(&self) -> Option<OsString> {
        env::join_paths(&self.programs).ok()
    }
}

fn cli_help(path: &Path) -> bool {
    let Ok(output) = std::process::Command::new(path).arg("--help").output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains("recall") && text.contains("remember")
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}
