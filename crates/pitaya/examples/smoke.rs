//! Drives the real app, behind the app that the user works in.
//!
//! `cargo run -p pitaya --example smoke PHASE DATA VAULT PICTURE` runs one phase on a copy of a
//! vault, with the app's own files in `DATA`.
//!
//! - `write` opens the vault, types, waits for the save, splits and quits right after more typing.
//! - `check` starts again with the same data and looks for the panes and every word.
//! - `measure` times a big vault that has a `Large.md`.
//! - `look` takes pictures. macOS draws no window that others cover, so it stops when that is the
//!   case. `PICTURE` is a program that saves an image of a window: it gets the process id and a name.

use std::{
    cell::Cell,
    env,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, bail, ensure};
use gpui::{
    Action, AnyWindowHandle, App, AppContext, AsyncApp, Entity, Keystroke, PlatformInput,
    ScrollDelta, ScrollEvent, WindowHandle, point, px,
};
use pitaya::Arguments;
use vault::VaultPath;
use workspace::{
    Shell, VaultSearch, Workspace,
    actions::{
        CloseTab, FocusSidebar, Quit, SplitRight, ToggleSidebar, UseDarkAppearance,
        UseLightAppearance,
    },
};

const NOTE: &str = "Welcome.md";
const OTHER_NOTE: &str = "Recipes/Bread.md";
const PATIENCE: Duration = Duration::from_secs(20);
const SAVED: &str = "saved words ";
const LAST: &str = "last words ";

struct Driver {
    window: WindowHandle<Shell>,
    vault: PathBuf,
    picture: PathBuf,
}

async fn wait_for<T>(
    what: &str,
    cx: &mut AsyncApp,
    mut look: impl FnMut(&mut App) -> Option<T>,
) -> anyhow::Result<T> {
    let started = Instant::now();
    loop {
        if let Some(found) = cx.update(&mut look) {
            println!("{what} after {} ms", started.elapsed().as_millis());
            return Ok(found);
        }
        if started.elapsed() > PATIENCE {
            bail!("waited in vain: {what}");
        }
        cx.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    }
}

impl Driver {
    async fn new(vault: PathBuf, picture: PathBuf, cx: &mut AsyncApp) -> anyhow::Result<Self> {
        let window = wait_for("the vault is open", cx, |cx| {
            let window = cx.windows().first()?.downcast::<Shell>()?;
            let is_open = window.read(cx).ok()?.workspace().is_some();
            is_open.then_some(window)
        })
        .await?;
        Ok(Self {
            window,
            vault,
            picture,
        })
    }

    fn read<R>(
        &self,
        cx: &mut AsyncApp,
        read: impl FnOnce(&Workspace, &App) -> R,
    ) -> anyhow::Result<R> {
        cx.update(|cx| {
            let shell = self.window.read(cx)?;
            let workspace = shell.workspace().context("no vault is open")?;
            Ok(read(workspace.read(cx), cx))
        })
    }

    /// An action reaches what has the focus only after that was drawn.
    fn act(&self, action: impl Action, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.draw(cx)?;
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(action), cx);
        })
    }

    fn write(&self, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        for letter in text.chars() {
            let key = Keystroke {
                key: match letter {
                    ' ' => "space".into(),
                    letter => letter.to_string(),
                },
                ..Keystroke::default()
            };
            AnyWindowHandle::from(self.window)
                .update(cx, |_, window, cx| window.dispatch_keystroke(key, cx))?;
        }
        Ok(())
    }

    fn on_disk(&self) -> anyhow::Result<String> {
        Ok(std::fs::read_to_string(self.vault.join(NOTE))?)
    }

    async fn take_picture(&self, name: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        let is_drawn = Rc::new(Cell::new(false));
        let drawn = is_drawn.clone();
        AnyWindowHandle::from(self.window).update(cx, |_, window, _| {
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| drawn.set(true));
                window.refresh();
            });
            window.refresh();
        })?;
        wait_for(name, cx, |_| is_drawn.get().then_some(())).await?;
        let picture = self.picture.clone();
        let taken = cx.background_spawn(async move {
            Command::new(picture)
                .arg(std::process::id().to_string())
                .arg(name)
                .status()
        });
        ensure!(taken.await?.success(), "no picture of {name}");
        Ok(())
    }

    fn workspace(&self, cx: &mut AsyncApp) -> anyhow::Result<Entity<Workspace>> {
        cx.update(|cx| {
            let shell = self.window.read(cx)?;
            Ok(shell.workspace().context("no vault is open")?.clone())
        })
    }

    /// Opens a note and draws it.
    async fn open(&self, note: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let note = VaultPath::parse(note)?;
        let workspace = self.workspace(cx)?;
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(note, None, window, cx);
            });
        })?;
        wait_for("the note is loaded", cx, |cx| {
            let pane = workspace.read(cx).pane().read(cx);
            pane.active_item().map(|_| ())
        })
        .await?;
        println!("its frame takes {} us", self.draw(cx)?.as_micros());
        Ok(())
    }

    fn draw(&self, cx: &mut AsyncApp) -> anyhow::Result<Duration> {
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            window.refresh();
            let started = Instant::now();
            window.draw(cx).clear(cx);
            started.elapsed()
        })
    }

    /// Scrolls the file tree and measures the event and the frame after it.
    async fn scroll_tree(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let mut frames = Vec::new();
        for _ in 0..400 {
            let started = Instant::now();
            AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
                let wheel = ScrollEvent {
                    position: point(px(120.), px(400.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-1500.))),
                    ..ScrollEvent::default()
                };
                window.dispatch_event(PlatformInput::Scroll(wheel), cx);
                window.draw(cx).clear(cx);
            })?;
            frames.push(started.elapsed());
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
        }
        frames.sort();
        println!(
            "{} tree frames: median {} us, 95% {} us, longest {} us",
            frames.len(),
            frames[frames.len() / 2].as_micros(),
            frames[frames.len() * 95 / 100].as_micros(),
            frames[frames.len() - 1].as_micros()
        );
        Ok(())
    }

    fn print_memory(when: &str) -> anyhow::Result<()> {
        let id = std::process::id().to_string();
        let output = Command::new("/usr/bin/footprint").arg(&id).output()?;
        let output = String::from_utf8_lossy(&output.stdout);
        let footprint = output.lines().find(|line| line.contains("Footprint:"));
        println!("memory {when}: {}", footprint.unwrap_or("unknown").trim());
        Ok(())
    }

    async fn measure_phase(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let workspace = self.workspace(cx)?;
        Self::print_memory("when the vault is open")?;
        self.scroll_tree(cx).await?;
        let started = Instant::now();
        loop {
            let waiting = self.read(cx, |workspace, cx| {
                workspace.vault().read(cx).search().read(cx).waiting()
            })?;
            if waiting == 0 {
                break;
            }
            ensure!(started.elapsed() < Duration::from_secs(300), "no index");
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        }
        println!("indexed {} ms later", started.elapsed().as_millis());
        Self::print_memory("with the index")?;
        for _ in 0..5 {
            self.open("Large.md", cx).await?;
            self.act(CloseTab, cx)?;
            wait_for("closed", cx, |cx| {
                let pane = workspace.read(cx).pane().read(cx);
                pane.active_path().is_none().then_some(())
            })
            .await?;
        }
        for query in ["silver 4", "wander", "garden/lad", "copper 77", "zephyr"] {
            let switcher = AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.open_quick_switcher(window, cx)
                })
            })?;
            switcher.update(cx, |switcher, cx| switcher.set_query(query, cx));
            wait_for("the switcher answers", cx, |cx| {
                (!switcher.read(cx).matches().is_empty()).then_some(())
            })
            .await?;
            self.act(ui::Cancel, cx)?;
            let search = AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.show_panel(VaultSearch::ID, window, cx);
                    workspace.panel::<VaultSearch>()
                })
            })?;
            let search = search.context("the search has no panel")?;
            search.update(cx, |search, cx| {
                search.set_query(query.trim_end_matches(char::is_numeric), cx);
            });
            wait_for("the search answers", cx, |cx| {
                (!search.read(cx).matches().is_empty()).then_some(())
            })
            .await?;
            self.act(ui::Cancel, cx)?;
        }
        self.open("Large.md", cx).await?;
        Self::print_memory("with a note of 1 MB")
    }

    async fn write_phase(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.open(NOTE, cx).await?;
        self.write(SAVED, cx)?;
        wait_for("the words are in the file", cx, |_| {
            self.on_disk().ok()?.contains(SAVED).then_some(())
        })
        .await?;
        self.act(SplitRight, cx)?;
        self.write(LAST, cx)
    }

    fn scroll_note(&self, top: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let workspace = self.workspace(cx)?;
        cx.update(|cx| {
            let view = workspace.read(cx).pane().read(cx).active_note();
            let editor = view.context("no note is open")?.read(cx).editor().clone();
            editor.update(cx, |editor, cx| editor.scroll_to(px(top), cx));
            Ok(())
        })
    }

    fn show_search(&self, query: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let workspace = self.workspace(cx)?;
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.show_panel(VaultSearch::ID, window, cx);
                let search = workspace.panel::<VaultSearch>();
                let search = search.context("the search has no panel")?;
                search.update(cx, |search, cx| search.set_query(query, cx));
                Ok(())
            })
        })?
    }

    async fn look_phase(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.act(UseLightAppearance, cx)?;
        self.open(NOTE, cx).await?;
        self.take_picture("light", cx).await?;
        self.scroll_note(120., cx)?;
        self.take_picture("light-scrolled", cx).await?;
        self.act(ToggleSidebar, cx)?;
        self.take_picture("light-no-sidebar", cx).await?;
        self.act(ToggleSidebar, cx)?;
        self.open(OTHER_NOTE, cx).await?;
        self.take_picture("light-tabs", cx).await?;
        self.show_search("crust", cx)?;
        self.take_picture("light-search", cx).await?;
        self.act(FocusSidebar, cx)?;
        self.act(UseDarkAppearance, cx)?;
        self.take_picture("dark-tabs", cx).await?;
        self.act(SplitRight, cx)?;
        self.take_picture("dark-split", cx).await?;
        self.act(UseLightAppearance, cx)?;
        self.take_picture("light-split", cx).await?;
        self.act(CloseTab, cx)?;
        self.act(CloseTab, cx)?;
        self.act(UseDarkAppearance, cx)?;
        self.take_picture("dark", cx).await
    }

    async fn check_phase(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let text = self.on_disk()?;
        ensure!(text.contains(SAVED), "the saved words are lost");
        ensure!(text.contains(LAST), "the words before the quit are lost");
        let panes = self.read(cx, |workspace, _| workspace.panes().count())?;
        ensure!(panes == 2, "{panes} panes came back");
        Ok(())
    }
}

async fn drive(phase: &str, vault: &Path, picture: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let driver = Driver::new(vault.to_owned(), picture.to_owned(), cx).await?;
    match phase {
        "write" => driver.write_phase(cx).await?,
        "check" => driver.check_phase(cx).await?,
        "measure" => driver.measure_phase(cx).await?,
        "look" => driver.look_phase(cx).await?,
        _ => bail!("the phase is write, check, measure or look"),
    }
    driver.act(Quit, cx)
}

fn main() -> anyhow::Result<()> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("warn,pitaya=info"));
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [phase, data_dir, vault, picture] = arguments.as_slice() else {
        bail!("usage: smoke write|check|measure|look DATA VAULT PICTURE");
    };
    let is_new = phase != "check";
    let vault = PathBuf::from(vault);
    let app = Arguments {
        app_id: ui::APP_ID,
        data_dir: data_dir.into(),
        paths: is_new.then(|| vault.clone()).into_iter().collect(),
        links: Vec::new(),
        in_background: true,
        sync: None,
    };
    let (phase, picture) = (phase.clone(), PathBuf::from(picture));
    pitaya::run(app, |cx| {
        cx.spawn(
            async move |cx| match drive(&phase, &vault, &picture, cx).await {
                Ok(()) => println!("{phase}: done"),
                Err(error) => {
                    println!("{phase}: FAILED: {error:#}");
                    cx.update(|cx| cx.quit());
                }
            },
        )
        .detach();
    });
    Ok(())
}
