//! Measures the memory and the speed of the real app on generated vaults, with and without sync.
//!
//! `cargo run --release -p app_benchmarks [-- [--app PROGRAM] [--commit HASH] [--runs N] [small] [large] [long]]`
//! `cargo run --release -p app_benchmarks -- generate small|large|long FOLDER`
//!
//! Every run is a new process of the app on the same vault: of the packaged app that `--app` names,
//! or else of the app that was built into this program. The sync server runs in the process that
//! starts them, so its memory does not count. The report is Markdown on the standard output. See
//! docs/development/performance.md for what the numbers mean.

mod report;
mod sync_setup;
mod vaults;

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context as _, bail, ensure};
use pitaya::{
    Arguments as AppArguments,
    measure::{ARGUMENT, Folder, Measurement},
};

use report::{Case, Report};
use vaults::VaultKind;

const HELP: &str = "\
Usage: app-benchmarks [--app <program>] [--commit <hash>] [--runs <number>] [small] [large] [long]
       app-benchmarks generate small|large|long <new folder>

  small, large, long  the vaults to measure, all of them by default
  --app <program>     the packaged app to measure, instead of the app that this program holds
  --commit <hash>     the commit that the app was built from, for the report
  --runs <number>     how often the app starts again on each vault, 3 by default";
const RUNS: usize = 3;

struct Arguments {
    app: Option<PathBuf>,
    commit: Option<String>,
    runs: usize,
    kinds: Vec<VaultKind>,
}

impl Arguments {
    fn parse(mut given: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let (mut app, mut commit) = (None, None);
        let (mut runs, mut kinds) = (RUNS, Vec::new());
        while let Some(argument) = given.next() {
            if argument == "--app" {
                app = Some(given.next().context("--app needs a program")?.into());
            } else if argument == "--commit" {
                let hash = given.next().context("--commit needs a hash")?;
                let is_hash = hash.len() >= 7 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
                ensure!(is_hash, "--commit needs a hash");
                commit = Some(hash);
            } else if argument == "--runs" {
                runs = given.next().context("--runs needs a number")?.parse()?;
                ensure!(runs > 0, "--runs needs at least 1");
            } else if let Some(kind) = VaultKind::named(&argument) {
                kinds.push(kind);
            } else {
                bail!("unknown argument {argument}\n\n{HELP}");
            }
        }
        if kinds.is_empty() {
            kinds = VaultKind::ALL.to_vec();
        }
        Ok(Self {
            app,
            commit,
            runs,
            kinds,
        })
    }
}

fn main() -> anyhow::Result<()> {
    if env::args().nth(1).as_deref() == Some(ARGUMENT) {
        return pitaya::launch("Pitaya", || {
            AppArguments::parse("Pitaya", env::args_os().skip(1))
        });
    }
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("error"));
    let given: Vec<String> = env::args().skip(1).collect();
    let given: Vec<&str> = given.iter().map(String::as_str).collect();
    match given[..] {
        ["generate", kind, folder] => {
            let kind = VaultKind::named(kind).context(HELP)?;
            vaults::generate(kind, Path::new(folder))?;
            Ok(())
        }
        ["--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => compare(Arguments::parse(env::args().skip(1))?),
    }
}

fn compare(arguments: Arguments) -> anyhow::Result<()> {
    let is_packaged = arguments.app.is_some();
    let app = arguments.app.map_or_else(env::current_exe, Ok)?;
    let mut cases = Vec::new();
    for &kind in &arguments.kinds {
        let temporary = tempfile::tempdir()?;
        let folder = Folder::new(temporary.path(), &vaults::plan())?;
        eprintln!("{kind}: writing the vault");
        let size = vaults::generate(kind, &folder.vault())?;

        eprintln!("{kind}: first start");
        let first = start_app(&app, &folder, None)?;
        if !first.is_optimized {
            eprintln!("This build is not optimized, so its numbers say little. Use --release.");
        }
        let mut again = Vec::new();
        for run in 1..=arguments.runs {
            eprintln!("{kind}: run {run} of {}", arguments.runs);
            again.push(start_app(&app, &folder, None)?);
        }
        cases.push(Case {
            kind,
            size,
            first: Some(first),
            again,
        });

        eprintln!("{kind}: uploading the vault to the sync server");
        let port = sync_setup::upload(&folder)?;
        let mut again = Vec::new();
        for run in 1..=arguments.runs {
            eprintln!("{kind}: run {run} of {} with sync", arguments.runs);
            again.push(start_app(&app, &folder, Some(port))?);
        }
        cases.push(Case {
            kind,
            size,
            first: None,
            again,
        });
    }
    let report = Report {
        is_packaged,
        commit: arguments.commit,
        cases,
    };
    print!("{}", report.markdown());
    Ok(())
}

fn start_app(app: &Path, folder: &Folder, port: Option<u16>) -> anyhow::Result<Measurement> {
    let mut command = Command::new(app);
    command.arg(ARGUMENT).arg(folder.path());
    command.args(port.map(|port| port.to_string()));
    let output = command.stderr(Stdio::inherit()).output();
    let output = output.context("the app did not start")?;
    ensure!(
        output.status.success(),
        "the app ended with {}",
        output.status
    );
    serde_json::from_slice(&output.stdout).context("the app did not measure to the end")
}
