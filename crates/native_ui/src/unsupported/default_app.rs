use std::{env, path::PathBuf, process::Command};

use anyhow::{Context as _, ensure};
use gpui::{App, AppContext as _, Task};

use crate::MarkdownApp;

const MARKDOWN: &str = "text/markdown";

pub(crate) fn markdown_app(app_id: &str) -> MarkdownApp {
    let entry = format!("{app_id}.desktop");
    if !is_installed(&entry) {
        return MarkdownApp::Unregistered;
    }
    match xdg_mime(&["query", "default", MARKDOWN]) {
        Ok(chosen) if chosen.trim() == entry => MarkdownApp::This,
        Ok(_) => MarkdownApp::Other,
        Err(error) => {
            log::warn!("the system does not say what opens Markdown files: {error:#}");
            MarkdownApp::Other
        }
    }
}

pub(crate) fn open_markdown_here(app_id: &str, cx: &App) -> Task<anyhow::Result<()>> {
    let entry = format!("{app_id}.desktop");
    cx.background_spawn(async move { xdg_mime(&["default", &entry, MARKDOWN]).map(drop) })
}

fn is_installed(entry: &str) -> bool {
    let own = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(env::home_dir()?.join(".local/share")));
    let shared = env::var_os("XDG_DATA_DIRS").filter(|folders| !folders.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders = own.into_iter().chain(env::split_paths(&shared));
    folders.any(|folder| folder.join("applications").join(entry).is_file())
}

fn xdg_mime(arguments: &[&str]) -> anyhow::Result<String> {
    let output = Command::new("xdg-mime").args(arguments).output();
    let output = output.context("xdg-mime did not start")?;
    ensure!(
        output.status.success(),
        "xdg-mime: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
