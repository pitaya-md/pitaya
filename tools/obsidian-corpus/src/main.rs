//! Starts each pinned plugin on a sample vault, uses it, and reports whether it started, whether it
//! did its job, and which APIs it missed.

mod checks;
mod notes;
mod report;
mod sample_vault;
mod session;
mod worker;

use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use plugin_host::FormFactor;
use report::{PluginReport, Summary};
use serde::Deserialize;
use thiserror::Error;

const USAGE: &str = "usage: obsidian_corpus [--jobs N] [--phone] [plugin-id]...";
const WORKER_LIMIT: Duration = Duration::from_secs(300);
const DEFAULT_JOBS: usize = 3;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Path(#[from] plugin_host::InvalidPath),
    #[error(transparent)]
    Host(#[from] plugin_host::HostError),
    #[error(transparent)]
    Spawn(#[from] plugin_host::SpawnError),
    #[error("{USAGE}")]
    Usage,
    #[error("{0} is not downloaded. Run `bun scripts/download.ts` in tools/obsidian-corpus")]
    NotDownloaded(String),
}

#[derive(Debug, Deserialize)]
struct PinnedPlugin {
    id: String,
    version: String,
}

struct Options {
    worker: Option<String>,
    jobs: usize,
    form_factor: FormFactor,
    ids: Vec<String>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, Error> {
        let mut options = Self {
            worker: None,
            jobs: DEFAULT_JOBS,
            form_factor: FormFactor::Desktop,
            ids: Vec::new(),
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--worker" => options.worker = Some(args.next().ok_or(Error::Usage)?),
                "--jobs" => {
                    options.jobs = args
                        .next()
                        .and_then(|jobs| jobs.parse().ok())
                        .filter(|&jobs| jobs > 0)
                        .ok_or(Error::Usage)?;
                }
                "--phone" => options.form_factor = FormFactor::Phone,
                flag if flag.starts_with('-') => return Err(Error::Usage),
                id => options.ids.push(id.to_owned()),
            }
        }
        Ok(options)
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn plugin_folder(id: &str) -> PathBuf {
    root().join("cache").join(id)
}

fn run_worker(plugin: &PinnedPlugin, form_factor: FormFactor) -> Result<PluginReport, Error> {
    let bundle_kb = fs::metadata(plugin_folder(&plugin.id).join("main.js"))?.len() as usize / 1024;
    let crashed = |error| PluginReport::crashed(&plugin.id, &plugin.version, bundle_kb, error);
    let mut command = Command::new(env::current_exe()?);
    command.args(["--worker", &plugin.id]);
    if form_factor == FormFactor::Phone {
        command.arg("--phone");
    }
    let mut child = command
        .env_clear()
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let output = child.stdout.take().map(|mut stdout| {
        thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).map(|_| text)
        })
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > WORKER_LIMIT {
            child.kill()?;
            child.wait()?;
            return Ok(crashed(format!("no result after {WORKER_LIMIT:?}")));
        }
        thread::sleep(Duration::from_millis(20));
    };
    let text = match output.map(thread::JoinHandle::join) {
        Some(Ok(text)) => text?,
        _ => String::new(),
    };
    if !status.success() {
        return Ok(crashed(format!("the process ended with {status}")));
    }
    Ok(serde_json::from_str(&text)?)
}

fn run_corpus(options: &Options) -> Result<(), Error> {
    let pinned: Vec<PinnedPlugin> =
        serde_json::from_str(&fs::read_to_string(root().join("corpus.json"))?)?;
    let selected: Vec<_> = pinned
        .into_iter()
        .filter(|plugin| options.ids.is_empty() || options.ids.contains(&plugin.id))
        .collect();
    if let Some(plugin) = selected
        .iter()
        .find(|plugin| !Path::exists(&plugin_folder(&plugin.id).join("main.js")))
    {
        return Err(Error::NotDownloaded(plugin.id.clone()));
    }
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..options.jobs {
            scope.spawn(|| {
                while let Some((index, plugin)) = Some(next.fetch_add(1, Ordering::Relaxed))
                    .and_then(|index| Some((index, selected.get(index)?)))
                {
                    let result = run_worker(plugin, options.form_factor);
                    results
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    results.sort_by_key(|(index, _)| *index);
    let reports = results
        .into_iter()
        .map(|(_, result)| result)
        .collect::<Result<Vec<_>, _>>()?;
    let form_factor = match options.form_factor {
        FormFactor::Desktop => "",
        FormFactor::Phone | FormFactor::Tablet => ".phone",
    };
    let part = if options.ids.is_empty() { "" } else { ".part" };
    let file = format!("report{form_factor}{part}.json");
    fs::write(root().join(file), serde_json::to_string_pretty(&reports)?)?;
    print!("{}", Summary(&reports).render());
    Ok(())
}

fn run() -> Result<(), Error> {
    let options = Options::parse(env::args().skip(1))?;
    match &options.worker {
        Some(id) => {
            let report = worker::run(&plugin_folder(id), options.form_factor)?;
            println!("{}", serde_json::to_string(&report)?);
            Ok(())
        }
        None => run_corpus(&options),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
