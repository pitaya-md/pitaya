//! The app that people try before a change is merged. It has its own data folder and starts with a
//! vault for tests, so that it never opens the vaults of an installed Pitaya by itself. It can also
//! write a vault of studies and show the app by itself, which an installed Pitaya has no code for.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod showcase;
mod study;

use std::{env, fs, path::Path};

use anyhow::{Context as _, bail};
use pitaya::{Arguments, data_dir_of};

const NAME: &str = "Pitaya Preview";
const APP_ID: &str = "app.pitaya.preview";
const WELCOME: &str = "# Test vault\n\nNothing here is real, so try anything.\n\n- [ ] Finish a task\n- [[Another note]]\n";
const ANOTHER_NOTE: &str = "# Another note\n\nBack to [[Welcome]].\n";
const WRITE_STUDIES: &str = "write-study-vault";

fn main() -> anyhow::Result<()> {
    let given: Vec<String> = env::args_os()
        .skip(1)
        .map_while(|argument| argument.into_string().ok())
        .collect();
    let rest = given.iter().skip(1).cloned();
    match given.first().map(String::as_str) {
        Some(showcase::COMMAND) => showcase::run(rest),
        Some(showcase::WINDOW) => showcase::run_window(rest),
        Some(WRITE_STUDIES) => match &given[1..] {
            [folder] => study::write(Path::new(folder), jiff::Zoned::now().date()),
            _ => bail!("usage: preview {WRITE_STUDIES} <new folder>"),
        },
        _ => pitaya::launch(NAME, arguments),
    }
}

fn arguments() -> anyhow::Result<Arguments> {
    let mut arguments = Arguments::parse(NAME, env::args_os().skip(1))?;
    arguments.app_id = APP_ID;
    let vault = arguments.data_dir.join("Test vault");
    if arguments.data_dir == data_dir_of(NAME)? && !vault.exists() {
        create(&vault).with_context(|| format!("cannot create {}", vault.display()))?;
        arguments.paths.push(vault);
    }
    Ok(arguments)
}

fn create(vault: &Path) -> std::io::Result<()> {
    fs::create_dir_all(vault)?;
    fs::write(vault.join("Welcome.md"), WELCOME)?;
    fs::write(vault.join("Another note.md"), ANOTHER_NOTE)
}
