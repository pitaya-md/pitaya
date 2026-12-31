//! The process that an agent starts to use the memory of one vault. It has no window and ends with
//! the agent.

use std::{
    ffi::OsString,
    io::{self, BufReader},
    path::PathBuf,
};

use agent_tools::Toolbox;
use anyhow::{Context as _, bail};
use memory::AgentId;

use crate::data_dir_of;

pub(crate) const ARGUMENT: &str = "mcp";

pub(crate) fn run(name: &str, mut arguments: impl Iterator<Item = OsString>) -> anyhow::Result<()> {
    let (mut agent, mut vault, mut data_dir) = (None, None, None);
    while let Some(argument) = arguments.next() {
        let option = match argument.to_str() {
            Some("--agent") => &mut agent,
            Some("--vault") => &mut vault,
            Some("--data-dir") => &mut data_dir,
            _ => bail!("unknown option {}, see pitaya --help", argument.display()),
        };
        *option = Some(arguments.next().context("an option needs a value")?);
    }
    let agent = agent.context("pitaya mcp needs --agent and the id that Pitaya gave the agent")?;
    let agent = AgentId::parse(&agent.to_string_lossy())?;
    let folder = PathBuf::from(vault.context("pitaya mcp needs --vault and a folder")?);
    let data_dir =
        data_dir.map_or_else(|| data_dir_of(name), |folder| Ok(PathBuf::from(folder)))?;
    let vault = agent_tools::join(&folder, &agent)?;
    sync_engine::follow_known_access(&vault, &data_dir.join("state.json"))?;
    let input = BufReader::new(io::stdin());
    mcp_server::serve(input, io::stdout(), Toolbox::new(vault, agent))?;
    Ok(())
}
