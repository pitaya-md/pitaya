use std::{env, fs, io, path::PathBuf, process, sync::mpsc};

use anyhow::{Context as _, bail};
use block2::RcBlock;
use gpui::{App, AppContext as _, Task};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSError, NSString, NSURL};

use crate::MarkdownApp;

/// The system tells the type of a file only for one that exists.
struct Example(PathBuf);

impl Example {
    fn new() -> io::Result<Self> {
        let file = env::temp_dir().join(format!("pitaya-{}.md", process::id()));
        fs::write(&file, "")?;
        Ok(Self(file))
    }

    fn url(&self) -> Retained<NSURL> {
        NSURL::fileURLWithPath(&NSString::from_str(&self.0.to_string_lossy()))
    }
}

impl Drop for Example {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

fn this_app() -> Option<Retained<NSURL>> {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier()?;
    Some(bundle.bundleURL())
}

pub(crate) fn markdown_app(_: &str) -> MarkdownApp {
    autoreleasepool(|_| {
        let Some(this) = this_app() else {
            return MarkdownApp::Unregistered;
        };
        let example = match Example::new() {
            Ok(example) => example,
            Err(error) => {
                log::warn!("the system does not say what opens Markdown files: {error}");
                return MarkdownApp::Other;
            }
        };
        let chosen = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&example.url());
        match chosen.and_then(|chosen| chosen.path()) == this.path() {
            true => MarkdownApp::This,
            false => MarkdownApp::Other,
        }
    })
}

pub(crate) fn open_markdown_here(_: &str, cx: &App) -> Task<anyhow::Result<()>> {
    cx.background_spawn(async { ask_system() })
}

fn ask_system() -> anyhow::Result<()> {
    autoreleasepool(|_| {
        let this = this_app().context("the app has no bundle")?;
        let example = Example::new()?;
        let (answer, answered) = mpsc::channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: The system passes an error that lives as long as the call, or null.
            let error = unsafe { error.as_ref() };
            let error = error.map(|error| error.localizedDescription().to_string());
            answer.send(error).ok();
        });
        NSWorkspace::sharedWorkspace()
            .setDefaultApplicationAtURL_toOpenContentTypeOfFileAtURL_completionHandler(
                &this,
                &example.url(),
                Some(&done),
            );
        match answered.recv()? {
            Some(error) => bail!(error),
            None => Ok(()),
        }
    })
}
