//! Shows the app by itself, for a recording: a first start without an account, a tour of a vault of
//! studies, and how fast notes open. Nothing of an installed Pitaya is read or changed.

mod actor;
mod pointer;
mod report;
mod script;
mod stage;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    time::Duration,
};

use anyhow::{Context as _, ensure};
use gpui::{App, AsyncApp, CursorHideMode, px, size};
use pitaya::{
    Arguments,
    measure::{self, Folder, Measurement, Plan},
};
use workspace::Shell;

use crate::study;
use actor::{Actor, Stopped};
use script::Showcase;
use stage::{Stage, TappedPlatform};

pub const COMMAND: &str = "showcase";
/// The process with the window, which the one that the person started waits for.
pub const WINDOW: &str = "showcase-window";
pub const HELP: &str = "\
Usage: preview showcase [--wait <seconds>] [--speed <times>]

  --wait <seconds>  the time to start the recording once the window is there, 10 by default
  --speed <times>   how fast it goes: 1 by default, 1.5 is faster, 0.8 is slower

Esc, a click or a move of the mouse ends the showcase, and the app stays open.";

const WAIT: u64 = 10;
/// 16:9, as people see videos, and small enough for every screen.
const WIDTH: f32 = 1280.;
const HEIGHT: f32 = 720.;
const VAULT: &str = "Studies";
const DATA: &str = "data";
/// The scenes name things in English, whatever the language of the computer is.
const SETTINGS: &str = r#"{"general":{"language":"en"}}"#;
const REPORT: &str = "measurement.json";
/// What is measured before the showcase.
const NOTES: [&str; 20] = [
    "History/Ancient Egypt.md",
    "History/Ancient Greece.md",
    "History/Industrial Revolution.md",
    "History/Renaissance.md",
    "History/Roman Empire.md",
    "History/Silk Road.md",
    "History/Space Race.md",
    "Mathematics/Complex numbers.md",
    "Mathematics/Conic sections.md",
    "Mathematics/Euler's identity.md",
    "Mathematics/Fibonacci and the golden ratio.md",
    "Mathematics/Integrals.md",
    "Mathematics/Limits.md",
    "Mathematics/Matrices.md",
    "Mathematics/Prime numbers.md",
    "Mathematics/Proof by induction.md",
    "Mathematics/Pythagorean theorem.md",
    "Mathematics/Quadratic equations.md",
    "Mathematics/Taylor series.md",
    "Mathematics/Unit circle.md",
];

/// Makes the vault, measures the app on a copy of it, and starts the window.
pub fn run(mut given: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut wait, mut speed) = (WAIT, 1.);
    while let Some(argument) = given.next() {
        match &*argument {
            "--wait" => wait = given.next().context(HELP)?.parse()?,
            "--speed" => speed = given.next().context(HELP)?.parse()?,
            _ => anyhow::bail!("{HELP}"),
        }
    }
    ensure!(
        (0.25..=4.).contains(&speed),
        "the speed is between 0.25 and 4"
    );
    let program = env::current_exe()?;
    let folder = tempfile::Builder::new()
        .prefix("pitaya-showcase-")
        .tempdir()?;
    let today = jiff::Zoned::now().date();
    study::write(&folder.path().join(VAULT), today)?;
    let data = folder.path().join(DATA);
    fs::create_dir(&data)?;
    fs::write(data.join("settings.json"), SETTINGS)?;

    println!("Measuring the app, about 20 seconds…");
    let measured = measure(&program, folder.path(), today)?;
    fs::write(folder.path().join(REPORT), measured)?;

    println!("The showcase begins {wait} seconds after the window opens. Start your recording.");
    println!("Esc, a click or a move of the mouse ends it.");
    let ended = Command::new(program)
        .arg(WINDOW)
        .arg(folder.path())
        .arg(wait.to_string())
        .arg(speed.to_string())
        .status()?;
    ensure!(ended.success(), "the app ended with {ended}");
    Ok(())
}

fn measure(program: &Path, folder: &Path, today: jiff::civil::Date) -> anyhow::Result<Vec<u8>> {
    let folder = folder.join("measured");
    fs::create_dir(&folder)?;
    let notes = NOTES.map(str::to_owned).to_vec();
    let queries = ["derivative", "roman", "proof", "calculus"];
    let plan = Plan {
        notes,
        queries: queries.map(str::to_owned).to_vec(),
    };
    let folder = Folder::new(&folder, &plan)?;
    study::write(&folder.vault(), today)?;
    let output = Command::new(program)
        .arg(measure::ARGUMENT)
        .arg(folder.path())
        .stderr(Stdio::inherit())
        .output()?;
    ensure!(
        output.status.success(),
        "the measurement ended with {}",
        output.status
    );
    Ok(output.stdout)
}

pub fn run_window(mut given: impl Iterator<Item = String>) -> anyhow::Result<()> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("error"));
    let folder = PathBuf::from(given.next().context("the showcase has no folder")?);
    let wait = given.next().context("the showcase has no time to wait")?;
    let wait = wait.parse()?;
    let speed = given.next().context("the showcase has no speed")?.parse()?;
    let measurement: Measurement = serde_json::from_slice(&fs::read(folder.join(REPORT))?)?;
    let vault = folder.join(VAULT);

    let stage = Rc::new(Stage::new(size(px(WIDTH), px(HEIGHT))));
    stage.folder.replace(Some(vault.clone()));
    let platform = TappedPlatform {
        system: gpui_platform::current_platform(false),
        stage: stage.clone(),
    };
    let arguments = Arguments {
        app_id: crate::APP_ID,
        data_dir: folder.join(DATA),
        paths: Vec::new(),
        links: Vec::new(),
        in_background: false,
        sync: Some(measure::local_services(None)),
    };
    let reader = pdf::Launch::this_app()?;
    let app = gpui::Application::with_platform(Rc::new(platform));
    pitaya::run_on(app, arguments, move |cx| {
        cx.set_global(pdf_ui::PdfLaunch(reader));
        cx.set_cursor_hide_mode(CursorHideMode::Never);
        cx.spawn(async move |cx| {
            if let Err(error) = play(wait, speed, &vault, measurement, stage, cx).await {
                match error.is::<Stopped>() {
                    true => println!("The showcase was stopped. The app stays open."),
                    false => eprintln!("The showcase stopped: {error:#}"),
                }
            }
        })
        .detach();
    });
    Ok(())
}

async fn play(
    wait: u64,
    speed: f32,
    vault: &Path,
    measurement: Measurement,
    stage: Rc<Stage>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let window = loop {
        let window = cx.update(|cx: &mut App| cx.windows().into_iter().next());
        match window.and_then(|window| window.downcast::<Shell>()) {
            Some(window) => break window,
            None => {
                let look = cx.background_executor().timer(Duration::from_millis(20));
                look.await;
            }
        }
    };
    let actor = Actor::new(window.into(), stage, speed)?;
    actor.rest(Duration::from_secs(wait), cx).await?;
    let showcase = Showcase {
        actor: &actor,
        window,
        vault,
        measurement: &measurement,
    };
    println!("{}", showcase.play(cx).await?);
    Ok(())
}
