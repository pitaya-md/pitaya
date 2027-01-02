//! The Pitaya desktop app: startup, the menu bar and the folder of its own files. The binary only
//! reads the command line, so that a script can start the same app and drive it.

mod error_log;
mod licenses;
mod mcp;
pub mod measure;
mod menus;

use std::{
    env,
    ffi::OsString,
    io::{self, Write as _},
    mem,
    path::PathBuf,
    time::{Duration, Instant},
};

use agent_ui::AgentProgram;
use anyhow::{Context as _, bail};
use async_channel::{Receiver, Sender};
use gpui::{App, Application, QuitMode, WindowingRequest};
use settings_ui::DeviceConfig;
use sync_ui::SyncServices;
use workspace::{
    AppLink, AppStore, IdTaken, Shell, file_of_address, open_app_link, open_from_outside,
};

language::translations!();

const HELP: &str = "\
Pitaya, a workspace for Markdown notes in folders of your own

Usage: pitaya [--data-dir <folder>] [<vault or file>...] [pitaya://<link>...]

  <vault>              opens this folder as a vault
  <file>               opens this file in the vault that it is in, or a text file that is in none
                       over the latest vault
  pitaya://<link>      opens what the link leads to
  --data-dir <folder>  keeps the state of the app, such as its list of vaults, in this folder
  -h, --help           shows this help
  -V, --version        shows the version

pitaya mcp --agent <id> --vault <vault> [--data-dir <folder>]
  answers an agent over the standard input, once agent memory is on in the vault

Without a vault or file it opens the windows of the last time.";

type Init = fn(&mut App) -> Result<(), IdTaken>;

/// What adds itself to the workspace. The panels stand in this order.
const FEATURES: &[(&str, Init)] = &[
    ("properties", properties_panel::init),
    ("databases", database_ui::init),
    ("bookmarks", bookmarks_ui::init),
    ("tasks", tasks_ui::init),
    ("tags", tags_ui::init),
    ("the graph", graph_ui::init),
    ("templates and daily notes", templates_ui::init),
    ("deleted notes", history_ui::init),
    ("backlinks and outline", note_sidebar::init),
    ("comments", comments_ui::init),
    ("links to missing notes", live_index::show_missing_links),
    ("icons of notes", live_index::show_note_icons),
    ("suggestions while typing", note_suggestions::init),
    ("renaming with links", link_rename::init),
    ("word count", word_count::init),
    ("import and export", exchange_ui::init),
    ("PDF files", pdf_ui::init),
    ("pictures", image_viewer::init),
    ("canvases", canvas_ui::init),
    ("drawings", diagram_ui::init),
    ("formulas", formula_ui::init),
    ("sync", sync_ui::init),
    ("sharing", sharing_ui::init),
    ("teams", teams_ui::init),
    ("live editing", collab_ui::init),
    ("plugins", plugin_ui::init),
    ("marketplace", marketplace_ui::init),
    ("onboarding", onboarding::init),
    ("agents", agent_ui::init),
    ("pip", pip_ui::init),
    ("updates", updates_ui::init),
    ("licences", licenses::init),
    ("the error log", error_log::init_command),
];

pub struct Arguments {
    pub app_id: &'static str,
    /// Where the app keeps its own state, such as the list of vaults.
    pub data_dir: PathBuf,
    /// Folders to open as vaults, and files.
    pub paths: Vec<PathBuf>,
    /// Addresses that a website or an email opens the app with.
    pub links: Vec<String>,
    /// For a script. Leaves the app that the user works in at the front, has no icon in the Dock, and does
    /// not look for new versions.
    pub in_background: bool,
    /// The network and the keychain that sync uses. Those of the system when there is none.
    pub sync: Option<SyncServices>,
}

impl Arguments {
    /// `name` is that of the app, whose own folder is the one for its state unless they name another.
    pub fn parse(
        name: &str,
        mut arguments: impl Iterator<Item = OsString>,
    ) -> anyhow::Result<Self> {
        let mut data_dir = None;
        let (mut paths, mut links) = (Vec::new(), Vec::new());
        while let Some(argument) = arguments.next() {
            match argument.to_str() {
                Some("--data-dir") => {
                    let folder = arguments.next().context("--data-dir needs a folder")?;
                    data_dir = Some(folder.into());
                }
                // The installer for Windows registers it. The system puts an address into the command
                // line as it is, so one with quotes in it could add options of its own.
                Some("--link") => {
                    let link = arguments.next().and_then(|link| link.into_string().ok());
                    let link =
                        link.filter(|link| AppLink::is_one(link) && arguments.next().is_none());
                    links.push(link.context("--link needs one link and nothing after it")?);
                }
                Some(option) if option.starts_with('-') => {
                    bail!("unknown option {option}, see pitaya --help");
                }
                Some(link) if AppLink::is_one(link) => links.push(link.to_owned()),
                text => {
                    let file = text.and_then(file_of_address);
                    paths.push(file.unwrap_or_else(|| argument.into()));
                }
            }
        }
        Ok(Self {
            app_id: ui::APP_ID,
            data_dir: data_dir.map_or_else(|| data_dir_of(name), Ok)?,
            paths,
            links,
            in_background: false,
            sync: None,
        })
    }
}

pub fn data_dir_of(name: &str) -> anyhow::Result<PathBuf> {
    if cfg!(windows) {
        let folder = env::var_os("LOCALAPPDATA").context("the user has no folder for app data")?;
        return Ok(PathBuf::from(folder).join(name));
    }
    let home = env::home_dir().context("the user has no home folder")?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library/Application Support").join(name));
    }
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.unwrap_or_else(|| home.join(".local/share"));
    Ok(data.join(name.to_lowercase().replace(' ', "-")))
}

/// The whole `main` of a program that is the app. PDF files are read in a second process of the same
/// program, and an agent starts one more, so those never get as far as `arguments`. `name` is the one
/// for [`data_dir_of`].
pub fn launch(
    name: &str,
    arguments: impl FnOnce() -> anyhow::Result<Arguments>,
) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    heap_limits::give_back_large_blocks();
    let mut given = env::args_os().skip(1);
    let first = given.next();
    match first.as_ref().and_then(|argument| argument.to_str()) {
        Some(pdf::CHILD_ARGUMENT) => {
            pdf::run_as_child(given.next());
            return Ok(());
        }
        Some(mcp::ARGUMENT) => {
            error_log::init();
            return mcp::run(name, given);
        }
        Some(measure::ARGUMENT) => {
            error_log::init();
            let folder = given.next().context("there is no folder to measure")?;
            let port = given.next().map(|port| port.to_string_lossy().parse());
            return measure::run(folder.into(), port.transpose()?);
        }
        Some("--help" | "-h") => return Ok(writeln!(io::stdout(), "{HELP}")?),
        Some("--version" | "-V") => {
            let version = env!("CARGO_PKG_VERSION");
            return Ok(writeln!(io::stdout(), "Pitaya {version}")?);
        }
        _ => {}
    }
    error_log::init();
    let arguments = arguments()?;
    let reader = pdf::Launch::this_app()?;
    #[cfg(any(windows, target_os = "linux"))]
    let Some(only_app) = claim(&arguments)? else {
        return Ok(());
    };
    error_log::keep_in(&arguments.data_dir);
    let is_usual = data_dir_of(name).is_ok_and(|usual| usual == arguments.data_dir);
    let own_data_dir = (!is_usual).then(|| std::path::absolute(&arguments.data_dir));
    let program = AgentProgram::this_app(own_data_dir.transpose()?);
    run(arguments, move |cx| {
        if let Some(program) = program {
            cx.set_global(program);
        }
        cx.set_global(pdf_ui::PdfLaunch(reader));
        #[cfg(any(windows, target_os = "linux"))]
        follow_requests(only_app, cx);
        #[cfg(target_os = "linux")]
        follow_end_signals(cx);
    });
    Ok(())
}

/// Runs the app until it quits. `on_start` is called when its windows are opening.
pub fn run(arguments: Arguments, on_start: impl FnOnce(&mut App) + 'static) {
    run_on(gpui_platform::application(), arguments, on_start);
}

/// [`run`] on a platform of the caller.
pub fn run_on(
    app: Application,
    mut arguments: Arguments,
    on_start: impl FnOnce(&mut App) + 'static,
) {
    let started = Instant::now();
    let store = AppStore::load(arguments.data_dir.join("state.json"));
    let mut app = app
        .with_assets(ui::Assets)
        .with_quit_mode(QuitMode::Explicit);
    if arguments.in_background {
        app = app.with_windowing(WindowingRequest::Headless);
    }
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            workspace::reopen_windows(cx);
        }
    });
    // macOS can name a link before the app has started, and has no context to open it with.
    let (sender, links) = async_channel::unbounded();
    for link in mem::take(&mut arguments.links) {
        send_link(&sender, link);
    }
    app.on_open_urls(move |addresses| {
        for link in addresses {
            send_link(&sender, link);
        }
    });
    app.run(move |cx| {
        start(store, arguments, started, cx);
        follow_links(links, cx);
        on_start(cx);
    });
}

fn send_link(sender: &Sender<String>, link: String) {
    if sender.try_send(link).is_err() {
        log::warn!("a link came while the app was ending");
    }
}

fn follow_links(links: Receiver<String>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(link) = links.recv().await {
            cx.update(|cx| match file_of_address(&link) {
                Some(file) => {
                    cx.activate(true);
                    open_from_outside(vec![file], cx);
                }
                None => open_app_link(&link, cx),
            });
        }
    })
    .detach();
}

/// Nothing when an app that runs already takes over what this one was asked for.
#[cfg(any(windows, target_os = "linux"))]
fn claim(arguments: &Arguments) -> anyhow::Result<Option<only_app::OnlyApp>> {
    let paths = arguments.paths.iter().map(std::path::absolute);
    let paths = paths.collect::<Result<Vec<_>, _>>()?;
    let paths = paths.iter().map(|path| path.as_os_str());
    let wanted = paths.chain(arguments.links.iter().map(AsRef::as_ref));
    Ok(only_app::OnlyApp::claim(&arguments.data_dir, wanted)?)
}

/// Ends the app with everything saved when the session ends or somebody stops it. Nobody may be there
/// to answer a question, so what cannot be saved becomes a draft, as when macOS ends the app.
#[cfg(target_os = "linux")]
fn follow_end_signals(cx: &mut App) {
    let mut signals = match end_signals::EndSignals::watch() {
        Ok(signals) => signals,
        Err(error) => return log::error!("the app cannot tell when the system ends it: {error}"),
    };
    let (sender, ended) = async_channel::bounded(1);
    std::thread::spawn(move || match signals.wait() {
        Ok(()) => sender.send_blocking(()).ok(),
        Err(error) => {
            log::error!("the app cannot tell when the system ends it: {error}");
            None
        }
    });
    cx.spawn(async move |cx| {
        if ended.recv().await.is_ok() {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Does what other starts of the app were asked for.
#[cfg(any(windows, target_os = "linux"))]
fn follow_requests(only_app: only_app::OnlyApp, cx: &mut App) {
    cx.spawn(async move |cx| {
        // The task has to own all of it, also the lock.
        let only_app = only_app;
        while let Ok(request) = only_app.requests.recv().await {
            cx.update(|cx| {
                if workspace::is_quitting(cx) || !request.accept() {
                    return;
                }
                if request.wanted.is_empty() {
                    workspace::show_app(cx);
                }
                let mut paths = Vec::new();
                for wanted in &request.wanted {
                    match wanted.to_str() {
                        Some(link) if AppLink::is_one(link) => open_app_link(link, cx),
                        _ => paths.push(wanted.into()),
                    }
                }
                open_from_outside(paths, cx);
            });
        }
    })
    .detach();
}

fn start(store: AppStore, arguments: Arguments, started: Instant, cx: &mut App) {
    cx.set_global(ui::AppId(arguments.app_id));
    cx.set_app_identity(arguments.app_id, "Pitaya");
    ui::init(cx);
    settings_ui::init(cx);
    DeviceConfig::init(&arguments.data_dir, cx);
    settings_ui::follow_language(cx);
    workspace::init(store, cx);
    live_index::init(cx);
    if let Some(sync) = arguments.sync {
        cx.set_global(sync);
    }
    for (name, init) in FEATURES {
        if arguments.in_background && *name == "updates" {
            continue;
        }
        if let Err(error) = init(cx) {
            log::error!("{name} cannot be used: {error:#}");
        }
    }
    menus::init(cx);
    report_first_frame(started, cx);
    if arguments.paths.is_empty() {
        workspace::restore_windows(cx);
    } else {
        open_from_outside(arguments.paths, cx);
    }
    if !arguments.in_background {
        cx.activate(true);
    }
}

fn report_first_frame(started: Instant, cx: &mut App) {
    cx.observe_new(move |_: &mut Shell, window, _| {
        if let Some(window) = window {
            window.on_next_frame(move |_, _| {
                let elapsed = started.elapsed();
                if elapsed < Duration::from_secs(60) {
                    log::info!("first frame after {} ms", elapsed.as_millis());
                }
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, thread};

    use gpui::{OperatingSystem, PlatformInfo, TestAppContext};
    use vault::VaultPath;
    use workspace::{LoadedVault, actions::CloseVault};

    use super::*;

    fn start_features(data: &Path, cx: &mut App) {
        ui::init(cx);
        settings_ui::init(cx);
        DeviceConfig::init(data, cx);
        workspace::init(AppStore::load(data.join("state.json")), cx);
        live_index::init(cx);
        for (name, init) in FEATURES {
            assert!(init(cx).is_ok(), "{name}");
        }
        menus::init(cx);
    }

    #[test]
    fn an_address_of_a_website_adds_no_options() {
        let parse = |given: &[&str]| Arguments::parse("Pitaya", given.iter().map(OsString::from));
        let link = "pitaya://sync/checkout-complete";
        let arguments = parse(&["--data-dir", "/data", "--link", link]).unwrap();
        assert_eq!(arguments.links, [link]);
        assert!(parse(&["--link", link, "--data-dir", "/other"]).is_err());
        assert!(parse(&["--link", "--data-dir", "/other"]).is_err());
        let given = ["file:///my%20notes/a.md", "/b.md"];
        let named = [PathBuf::from("/my notes/a.md"), "/b.md".into()];
        assert_eq!(parse(&given).unwrap().paths, named);
    }

    #[gpui::test]
    fn no_two_features_take_the_same_id(cx: &mut TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| start_features(data.path(), cx));
    }

    /// The system keeps most keys with Super for itself, and Command becomes Control there, which
    /// other keys have already.
    #[gpui::test]
    fn off_the_mac_no_shortcut_needs_super_or_stands_twice(cx: &mut TestAppContext) {
        let here = cx.update(|cx| cx.platform_info());
        let os = OperatingSystem::Linux;
        cx.set_platform_info(PlatformInfo { os, ..here });
        let data = tempfile::tempdir().unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| start_features(data.path(), cx));
        cx.update(|cx| {
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let bindings: Vec<_> = keymap.bindings().collect();
            for (index, binding) in bindings.iter().enumerate() {
                let mut keys = binding.keystrokes().iter();
                assert!(keys.all(|keys| !keys.modifiers().platform), "{binding:?}");
                let twice = bindings[index + 1..].iter().find(|other| {
                    other.keystrokes() == binding.keystrokes()
                        && other.predicate() == binding.predicate()
                        && !other.action().partial_eq(binding.action())
                });
                assert!(twice.is_none(), "{binding:?} and {twice:?}");
            }
        });
    }

    /// While anything still holds a vault, its folder is locked and cannot open again.
    #[gpui::test]
    fn no_feature_keeps_a_vault_that_was_closed(cx: &mut TestAppContext) {
        let (data, vault) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let plan = "---\nstatus: open\n---\n- [ ] Call Ada #home\n\n![[Trip.pdf]]\n\n\
                    ```mermaid\nflowchart LR\n  A --> B\n```\n";
        fs::write(vault.path().join("Plan.md"), plan).unwrap();
        fs::write(vault.path().join("Trip.pdf"), "not read").unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| start_features(data.path(), cx));
        let shell = cx.add_window(|window, cx| {
            let mut shell = Shell::new(window, cx);
            shell.open(vault.path().to_owned(), window, cx);
            shell
        });
        cx.run_until_parked();
        assert!(LoadedVault::open(vault.path()).is_err());

        let plan = VaultPath::parse("Plan.md").unwrap();
        let opened = shell.update(cx, |shell, window, cx| {
            let workspace = shell.workspace().unwrap().clone();
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(plan, None, window, cx)
            });
        });
        opened.unwrap();
        for _ in 0..20 {
            cx.run_until_parked();
            thread::sleep(Duration::from_millis(10));
        }

        cx.dispatch_action(shell.into(), CloseVault);
        let is_free = (0..500).any(|_| {
            cx.run_until_parked();
            thread::sleep(Duration::from_millis(10));
            LoadedVault::open(vault.path()).is_ok()
        });
        assert!(is_free);
    }
}
