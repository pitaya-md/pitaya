//! The app that people try before a change is merged. It has its own data folder and starts with a
//! vault for tests, so that it never opens the vaults of an installed Pitaya by itself.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{env, fs, path::Path};

use anyhow::Context as _;
use pitaya::{Arguments, data_dir_of};

const NAME: &str = "Pitaya Preview";
const WELCOME: &str = "# Test vault\n\nNothing here is real, so try anything.\n\n- [ ] Finish a task\n- [[Another note]]\n";
const ANOTHER_NOTE: &str = "# Another note\n\nBack to [[Welcome]].\n";

fn main() -> anyhow::Result<()> {
    pitaya::launch(NAME, arguments)
}

fn arguments() -> anyhow::Result<Arguments> {
    let mut arguments = Arguments::parse(NAME, env::args_os().skip(1))?;
    arguments.app_id = "app.pitaya.preview";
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
