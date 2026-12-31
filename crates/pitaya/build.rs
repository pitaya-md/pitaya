use std::{env, error::Error};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=windows");
    if env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        let version = env::var("CARGO_PKG_VERSION")?;
        let numbers = ["MAJOR", "MINOR", "PATCH"]
            .map(|part| env::var(format!("CARGO_PKG_VERSION_{part}")))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let macros = [
            format!("VERSION=\"{version}\""),
            format!("NUMBERS={},0", numbers.join(",")),
        ];
        embed_resource::compile("windows/pitaya.rc", macros).manifest_optional()?;
    }
    Ok(())
}
