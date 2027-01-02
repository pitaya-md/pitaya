//! What went wrong, in a file that a person can find and send. It stays on the computer and must
//! not tell what the notes say or how they are called, so it holds less than the terminal does.

use std::{
    backtrace::Backtrace,
    env, fmt,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    process,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError},
};

use gpui::{App, actions};
use image_base::image_base;
use jiff::{Timestamp, Unit};
use language::tr;
use log::{Level, LevelFilter, Log, Metadata, Record};
use workspace::{Command, Commands, IdTaken, MenuName};

/// The file before it is as long at most.
const MOST_BYTES: u64 = 1024 * 1024;
const MOST_CHARACTERS: usize = 500;
const MOST_FRAMES: usize = 60;
const HIDDEN: &str = "[hidden]";

/// The crates whose messages are written for people here. Everything else, such as plugins, themes,
/// templates, diagrams and libraries, can repeat the text that it was given, so the file only says
/// where its message comes from. Paths in a vault are left out in each case.
const TOLD_IN_WORDS: [&str; 29] = [
    "comments",
    "comments_ui",
    "end_signals",
    "exchange_ui",
    "history_ui",
    "link_rename",
    "live_index",
    "marketplace",
    "marketplace_ui",
    "native_ui",
    "note_edit",
    "notes_index",
    "onboarding",
    "only_app",
    "pdf",
    "pdf_ui",
    "pitaya",
    "settings",
    "settings_ui",
    "sharing_ui",
    "sync_client",
    "sync_engine",
    "sync_ui",
    "tasks_ui",
    "teams_ui",
    "updates",
    "updates_ui",
    "vault",
    "workspace",
];

/// They log sentences that were made for the screen, so only what stands before them is harmless.
const TOLD_BY_TITLE: [&str; 2] = ["workspace::workspace_view", "sharing_ui::team_templates"];

/// It warns of each character that the font for measuring a diagram lacks, which hides the rest.
const TOO_TALKATIVE: &str = "usvg::text";

actions!(
    pitaya,
    [
        /// Shows the file with the errors of the app in the file manager.
        ShowErrorLog,
    ]
);

static FILE: OnceLock<ErrorFile> = OnceLock::new();

/// Writes to the terminal. The file is there after [`keep_in`].
pub(crate) fn init() {
    let environment = env_logger::Env::default().default_filter_or("warn,pitaya=info");
    // Below this level it writes the address of a connection, with the ticket that opens a note.
    let terminal = env_logger::Builder::from_env(environment)
        .filter_module("tungstenite", LevelFilter::Debug)
        .build();
    let most = terminal.filter().max(LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(Logger { terminal })).is_ok() {
        log::set_max_level(most);
    }
}

/// Keeps the errors from now on in a file in the folder of the app's own data.
pub(crate) fn keep_in(data_dir: &Path) {
    let file = ErrorFile::new(&data_dir.join("logs"), MOST_BYTES);
    let start = format!(
        "Pitaya {} started on {} {}, process {}",
        env!("CARGO_PKG_VERSION"),
        env::consts::OS,
        env::consts::ARCH,
        process::id(),
    );
    if let Err(error) = file.append(&start) {
        return log::warn!("errors are kept in no file: {error}");
    }
    if FILE.set(file).is_err() {
        return;
    }
    let earlier = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        if let Some(file) = FILE.get() {
            file.append_at_once(&told_of_panic(panic)).ok();
        }
        earlier(panic);
    }));
}

pub(crate) fn init_command(cx: &mut App) -> Result<(), IdTaken> {
    let Some(file) = FILE.get() else {
        return Ok(());
    };
    cx.on_action(|_: &ShowErrorLog, cx| cx.reveal_path(&file.path));
    let command =
        Command::new("help.error-log", tr!("Show Error Log"), ShowErrorLog).menu(MenuName::Help, 1);
    Commands::register(tr!("Help"), [command], cx)
}

struct Logger {
    terminal: env_logger::Logger,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Warn || self.terminal.enabled(metadata)
    }

    fn log(&self, record: &Record) {
        if record.target().starts_with(TOO_TALKATIVE) {
            return;
        }
        language::in_english(|| {
            self.terminal.log(record);
            if record.level() <= Level::Warn && FILE.get().is_some() {
                write(&told(record));
            }
        });
    }

    fn flush(&self) {
        self.terminal.flush();
    }
}

/// A file that cannot be written has nowhere to say so: the terminal has the message already.
fn write(message: &str) {
    if let Some(file) = FILE.get() {
        file.append(message).ok();
    }
}

fn told(record: &Record) -> String {
    let place = record.module_path().unwrap_or_else(|| record.target());
    let line = record.line().unwrap_or_default();
    let level = record.level();
    let origin = place.split("::").next().unwrap_or(place);
    if !TOLD_IN_WORDS.contains(&origin) {
        return format!("{level} {place}:{line}");
    }
    let mut message = vault::without_paths(|| record.args().to_string());
    if TOLD_BY_TITLE.contains(&place) {
        message.truncate(message.find(": ").unwrap_or(message.len()));
    }
    format!("{level} {place}:{line} {}", without_private(&message))
}

fn told_of_panic(panic: &PanicHookInfo) -> String {
    // A library can put the text that it was given into its message.
    let is_own = panic
        .location()
        .is_some_and(|place| place.file().starts_with("crates"));
    let is_fixed = panic.payload().is::<&str>();
    let message = panic.payload_as_str().filter(|_| is_own || is_fixed);
    let place = panic.location().map(|location| {
        let parts: Vec<_> = location.file().rsplit(['/', '\\']).take(4).collect();
        let parts: Vec<_> = parts.into_iter().rev().collect();
        format!("{}:{}", parts.join("/"), location.line())
    });
    let frames = format!("{:#}", Backtrace::force_capture());
    let base = image_base().unwrap_or_default();
    // The lines between the frames name folders of the computer that built the app.
    let frames = frames
        .lines()
        .filter(|line| !line.trim_start().starts_with("at "));
    let frames = frames.map(|line| from_base(line, base));
    let frames: Vec<_> = frames.take(MOST_FRAMES).collect();
    format!(
        "PANIC {} {}\n{}",
        place.unwrap_or_default(),
        without_private(message.unwrap_or_default()),
        frames.join("\n"),
    )
}

/// A released app has no names of functions. The address in the program finds them in its symbols.
fn from_base(frame: &str, base: usize) -> String {
    let parts = frame.split_once(": ").and_then(|(number, rest)| {
        let (address, name) = rest.trim_start().split_once(" - ")?;
        let address = usize::from_str_radix(address.strip_prefix("0x")?, 16).ok()?;
        Some((number, address.checked_sub(base)?, name))
    });
    match parts {
        Some((number, address, name)) => format!("{number}: {address:#x} - {name}"),
        None => frame.to_owned(),
    }
}

/// Leaves out what could be private, and rather too much than too little: all that is quoted,
/// addresses, emails, tags, and what stands between two colons with a path in it, because names of files have
/// spaces. The words of a server can name a person or a group.
fn without_private(message: &str) -> String {
    let mut text = message.replace(char::is_control, " ");
    for (open, close) in [('`', '`'), ('"', '"'), ('“', '”')] {
        if let Some(start) = text.find(open) {
            let end = text.rfind(close).filter(|end| *end > start);
            let end = end.map_or(text.len(), |end| end + close.len_utf8());
            text.replace_range(start..end, HIDDEN);
        }
    }
    let words = text.split(' ').map(|word| {
        let is_private = word.contains("://") || word.contains('@') || word.starts_with('#');
        match (is_private, word.ends_with(':')) {
            (false, _) => word.to_owned(),
            (true, false) => HIDDEN.to_owned(),
            (true, true) => format!("{HIDDEN}:"),
        }
    });
    let text = words.collect::<Vec<_>>().join(" ");
    let mut is_of_server = false;
    let parts = text.split(": ").map(|part| {
        let was_of_server =
            std::mem::replace(&mut is_of_server, part.contains("he server answered "));
        let names_file = part.contains(['/', '\\']) || part.to_lowercase().contains(".md");
        if names_file || was_of_server {
            HIDDEN
        } else {
            part
        }
    });
    let text = parts.collect::<Vec<_>>().join(": ");
    text.chars().take(MOST_CHARACTERS).collect()
}

struct ErrorFile {
    path: PathBuf,
    /// The one before it. A third one goes.
    old: PathBuf,
    most_bytes: u64,
    last: Mutex<Last>,
}

/// The same error again and again would push out what came before it.
#[derive(Default)]
struct Last {
    message: String,
    repeated: u64,
}

impl ErrorFile {
    fn new(folder: &Path, most_bytes: u64) -> Self {
        Self {
            path: folder.join("Pitaya.log"),
            old: folder.join("Pitaya.old.log"),
            most_bytes,
            last: Mutex::default(),
        }
    }

    fn append(&self, message: &str) -> io::Result<()> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        self.append_after(last, message)
    }

    /// Leaves the message out instead of waiting: the thread that panics may hold the file itself.
    fn append_at_once(&self, message: &str) -> io::Result<()> {
        match self.last.try_lock() {
            Ok(last) => self.append_after(last, message),
            Err(TryLockError::Poisoned(last)) => self.append_after(last.into_inner(), message),
            Err(TryLockError::WouldBlock) => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    fn append_after(&self, mut last: MutexGuard<Last>, message: &str) -> io::Result<()> {
        if last.message == message {
            last.repeated += 1;
            return Ok(());
        }
        let repeated = last.repeated;
        *last = Last {
            message: message.to_owned(),
            repeated: 0,
        };
        let now = Timestamp::now();
        let now = now.round(Unit::Second).unwrap_or(now);
        if repeated > 0 {
            self.write(format_args!("{now} the same {repeated} more times\n"))?;
        }
        self.write(format_args!("{now} {message}\n"))
    }

    /// Opens the file each time, so that a person can delete it while the app runs.
    fn write(&self, line: fmt::Arguments) -> io::Result<()> {
        let line = line.to_string();
        let length = fs::metadata(&self.path).map_or(0, |file| file.len());
        if length > 0 && length + line.len() as u64 > self.most_bytes {
            fs::rename(&self.path, &self.old)?;
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&self.path)?.write_all(line.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use vault::VaultPath;

    use super::*;

    fn told_by(module: &'static str, arguments: fmt::Arguments) -> String {
        let mut record = Record::builder();
        record.level(Level::Error).module_path_static(Some(module));
        told(&record.line(Some(7)).args(arguments).build())
    }

    #[test]
    fn the_file_does_not_tell_what_is_private() {
        let note = VaultPath::parse("Health/My diagnosis.md").unwrap();
        let folder = VaultPath::parse("Divorce plans").unwrap();
        let told = [
            told_by(
                "workspace::document",
                format_args!("could not keep a draft of {note}: disk full"),
            ),
            told_by(
                "vault::history",
                format_args!("{folder} did not follow to {note:?}: disk full"),
            ),
            told_by(
                "vault",
                format_args!("/home/ana/My secret notes/b c.txt: disk full"),
            ),
            told_by(
                "vault",
                format_args!("could not read C:\\Users\\Ana\\secret plans: disk full"),
            ),
            told_by(
                "vault",
                format_args!("kept secret plans.md in the trash: disk full"),
            ),
            told_by(
                "settings",
                format_args!(
                    "invalid type: string \"secret\", expected `a \"secret\" b`: disk full"
                ),
            ),
            told_by(
                "sync_client",
                format_args!(
                    "https://sync.example/invite/secret refuses ana@example.com: the server answered 403: secret group is full: disk full"
                ),
            ),
            told_by(
                "workspace::workspace_view",
                format_args!("#secret/tag is still in 2 notes: my secret note was not changed"),
            ),
            told_by(
                "plugin_ui::plugins",
                format_args!("plugin a failed: secret words of a note, disk full"),
            ),
        ];
        for line in &told {
            for private in [
                "diagnosis",
                "Health",
                "Divorce",
                "ecret",
                "Ana",
                "ana",
                "example",
            ] {
                assert!(!line.contains(private), "{line}");
            }
        }
        for line in &told[..7] {
            assert!(line.ends_with(": disk full"), "{line}");
        }
        assert_eq!(
            told[0],
            "ERROR workspace::document:7 could not keep a draft of [hidden]: disk full"
        );
        assert_eq!(
            told[7],
            "ERROR workspace::workspace_view:7 [hidden] is still in 2 notes"
        );
        assert_eq!(told[8], "ERROR plugin_ui::plugins:7");
    }

    #[test]
    fn a_frame_has_its_address_in_the_program() {
        let base = image_base().unwrap();
        let frames = format!("{:#}", Backtrace::force_capture());
        let own = frames
            .lines()
            .find(|line| line.contains("error_log::tests"));
        let own = from_base(own.unwrap(), base);
        let address = own.split(": 0x").nth(1).unwrap().split(' ').next();
        assert!(usize::from_str_radix(address.unwrap(), 16).unwrap() < 1 << 32);
    }

    #[test]
    fn a_panic_does_not_leave_paths_hidden_or_wait_for_the_file() {
        let note = VaultPath::parse("a.md").unwrap();
        let hidden = panic::catch_unwind(|| vault::without_paths(|| panic!("while it writes")));
        assert!(hidden.is_err());
        assert_eq!(note.to_string(), "a.md");
        let folder = tempfile::tempdir().unwrap();
        let file = ErrorFile::new(folder.path(), MOST_BYTES);
        let held = file.last.lock().unwrap();
        assert!(file.append_at_once("a panic").is_err());
        drop(held);
        file.append_at_once("a panic").unwrap();
    }

    #[test]
    fn the_file_stays_small_and_counts_repeated_errors() {
        let folder = tempfile::tempdir().unwrap();
        let file = ErrorFile::new(folder.path(), 2_000);
        for _ in 0..500 {
            file.append("the same error").unwrap();
        }
        file.append("another error").unwrap();
        let text = fs::read_to_string(&file.path).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(text.contains("the same 499 more times"));
        for number in 0..500 {
            file.append(&format!("error {number}")).unwrap();
        }
        let text = fs::read_to_string(&file.path).unwrap();
        assert!(text.ends_with("error 499\n"));
        for path in [&file.path, &file.old] {
            assert!(fs::metadata(path).unwrap().len() <= 2_000);
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
