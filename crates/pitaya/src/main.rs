#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;

use pitaya::Arguments;

const NAME: &str = "Pitaya";

fn main() -> anyhow::Result<()> {
    pitaya::launch(NAME, || Arguments::parse(NAME, env::args_os().skip(1)))
}
