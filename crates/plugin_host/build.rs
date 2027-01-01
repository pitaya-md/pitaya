//! Bundles `packages/plugin-guest` with Bun and compiles it to Hermes bytecode, so that starting a
//! plugin does not parse the guest.

use std::{env, error::Error, fs, path::Path, process::Command};

use rusty_hermes::CompileOptions;

const GUEST: &str = "../../packages/plugin-guest";
const PLUGIN_API: &str = "../../packages/plugin-api/src";

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join(GUEST);
    let output = Path::new(&env::var("OUT_DIR")?).to_owned();
    for path in ["src", "scripts/build.ts", "package.json"] {
        println!("cargo::rerun-if-changed={GUEST}/{path}");
    }
    println!("cargo::rerun-if-changed={PLUGIN_API}");

    let status = Command::new("bun")
        .arg(root.join("scripts/build.ts"))
        .arg(&output)
        .current_dir(&root)
        .status()
        .map_err(|error| format!("Bun is needed to bundle {GUEST}: {error}"))?;
    if !status.success() {
        return Err(format!("{GUEST} did not bundle. Run `bun install` first").into());
    }

    // Without these checks the time limit could not stop the guest's own code.
    let options = CompileOptions::new()
        .optimize(true)
        .emit_async_break_check(true)
        .es6_block_scoping(true)
        .async_generators(true);
    for name in ["guest", "phone", "intl"] {
        let source = fs::read_to_string(output.join(name).with_extension("js"))?;
        let bytecode = rusty_hermes::compile(&source, &format!("pitaya:{name}"), &options)?;
        fs::write(output.join(name).with_extension("hbc"), bytecode)?;
    }
    Ok(())
}
