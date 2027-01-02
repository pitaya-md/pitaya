//! A hidden way to start the app that measures its memory and its speed, so that `app_benchmarks`
//! can measure the very program that people install. It only takes a folder with a [`Plan`], which
//! holds a generated vault and the data of the app. Of the network it reaches one port of this
//! computer, and it leaves the keychain alone.

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, bail, ensure};
use editor::Selection;
use gpui::{
    Action, AnyWindowHandle, App, AsyncApp, Context, Entity, Focusable, Keystroke, Pixels, Window,
    WindowHandle, px,
};
use live_index::LiveIndex;
use secrets::{MemorySecrets, Password};
use serde::{Deserialize, Serialize};
use sync_client::{
    Client, ClientOptions, DeviceInfo, HttpTransport, Request, Response, ServerUrl, SystemClock,
    Transport, TransportError,
};
use sync_ui::{SyncServices, VaultSync};
use vault::VaultPath;
use workspace::{
    Shell, VaultSearch, Workspace,
    actions::{CloseTab, Quit},
};

use crate::Arguments;

/// The first argument of a process that measures.
pub const ARGUMENT: &str = "--measure-app";

const PLAN: &str = "pitaya-measurement.json";
const EMAIL: &str = "ada@example.org";
const PASSWORD: &str = "correct horse battery";

const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How often something is looked at, and so how exact the times are.
const LOOK: Duration = Duration::from_micros(200);
const SAMPLE: Duration = Duration::from_millis(50);
/// The app finishes what it began before its memory counts.
const REST: Duration = Duration::from_secs(3);
const MEMORY_TIME: Duration = Duration::from_secs(5);
const TYPED: &str = "the quick brown fox jumps over the lazy dog and the cat sleeps on ";
const TYPED_TIMES: usize = 3;
/// About what one step of a wheel or a quick finger on a trackpad moves the text.
const SCROLL_STEP: Pixels = px(120.);
const SCROLLED_FRAMES: usize = 120;
const SYNCED: &str = "Synced";

/// What to do with a generated vault. No folder of a person has the file, so none is ever measured.
#[derive(Serialize, Deserialize)]
pub struct Plan {
    /// Where the notes are that are opened one after the other.
    pub notes: Vec<String>,
    pub queries: Vec<String>,
}

/// The folder that is measured, with a vault and the data of the app.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(root: &Path, plan: &Plan) -> anyhow::Result<Self> {
        fs::write(root.join(PLAN), serde_json::to_vec(plan)?)?;
        Ok(Self(root.to_owned()))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn vault(&self) -> PathBuf {
        self.0.join("Vault")
    }

    fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    fn plan(&self) -> anyhow::Result<Plan> {
        let plan = fs::read(self.0.join(PLAN)).context("this is no folder to measure")?;
        Ok(serde_json::from_slice(&plan)?)
    }
}

/// What one process of the app measured. Times are in milliseconds and memory in bytes.
#[derive(Serialize, Deserialize)]
pub struct Measurement {
    pub version: String,
    pub is_optimized: bool,
    /// From the start of the app to the first frame with the vault.
    pub opened: f64,
    /// From the start of the app until every note can be found and, with sync, is compared.
    pub ready: f64,
    pub idle_memory: f64,
    pub used_memory: f64,
    pub peak_memory: usize,
    pub open_note: Vec<f64>,
    pub search: Vec<f64>,
    pub scroll: Vec<f64>,
    pub keystroke: Vec<f64>,
}

/// The app on the vault of a [`Folder`]. It writes a [`Measurement`] to the standard output. With a
/// port, the vault is synced with the server that listens there on this computer.
pub(crate) fn run(folder: PathBuf, port: Option<u16>) -> anyhow::Result<()> {
    let folder = Folder(folder);
    let plan = folder.plan()?;
    let services = local_services(port);
    if let Some(port) = port {
        sign_in(&services, &local_server(port)?)?;
    }
    let peak = watch_peak();
    let started = Instant::now();
    let arguments = Arguments {
        app_id: ui::APP_ID,
        data_dir: folder.data(),
        paths: vec![folder.vault()],
        links: Vec::new(),
        in_background: true,
        sync: Some(services),
    };
    crate::run(arguments, move |cx| {
        cx.spawn(
            async move |cx| match drive(started, &plan, port.is_some(), &peak, cx).await {
                Ok(()) => cx.update(|cx| cx.dispatch_action(&Quit)),
                Err(error) => {
                    eprintln!("{error:#}");
                    std::process::exit(1);
                }
            },
        )
        .detach();
    });
    Ok(())
}

pub fn local_server(port: u16) -> anyhow::Result<ServerUrl> {
    Ok(format!("http://127.0.0.1:{port}").parse()?)
}

/// What sync needs to reach only the server at this port, and nothing without one. The session stays
/// in memory.
pub fn local_services(port: Option<u16>) -> SyncServices {
    SyncServices {
        official: None,
        plans: None,
        device: DeviceInfo {
            name: "Benchmark".to_owned(),
            kind: env::consts::OS.to_owned(),
        },
        transport: Arc::new(LocalServer {
            http: HttpTransport::new("Pitaya/benchmark"),
            base: port.map(|port| format!("http://127.0.0.1:{port}/")),
        }),
        secrets: Arc::new(MemorySecrets::default()),
        clock: Arc::new(SystemClock),
    }
}

/// Makes the account that the measured app signs in to.
pub fn register(services: &SyncServices, server: &ServerUrl) -> anyhow::Result<Client> {
    let client = client(services, server);
    client.register(EMAIL, &Password::new(PASSWORD.to_owned()), "Ada")?;
    Ok(client)
}

fn sign_in(services: &SyncServices, server: &ServerUrl) -> anyhow::Result<()> {
    client(services, server).sign_in(EMAIL, &Password::new(PASSWORD.to_owned()))?;
    Ok(())
}

fn client(services: &SyncServices, server: &ServerUrl) -> Client {
    Client::new(ClientOptions {
        server: server.clone(),
        device: services.device.clone(),
        transport: services.transport.clone(),
        secrets: services.secrets.clone(),
        clock: services.clock.clone(),
    })
}

/// Its connection for changes stays open and tells nothing. The test server answers it with every
/// change so far and ends it, so the app would connect again and again.
struct LocalServer {
    http: HttpTransport,
    base: Option<String>,
}

impl Transport for LocalServer {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        let base = self.base.as_deref();
        if !base.is_some_and(|base| request.url.starts_with(base)) {
            return Err(TransportError::Failed(
                "a measured app stays offline".to_owned(),
            ));
        }
        if !request.url.ends_with("/events") {
            return self.http.send(request);
        }
        Ok(Response {
            status: 200,
            headers: Vec::new(),
            body: Box::new(NothingYet),
        })
    }
}

struct NothingYet;

impl Read for NothingYet {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        loop {
            thread::park();
        }
    }
}

async fn drive(
    started: Instant,
    plan: &Plan,
    is_synced: bool,
    peak: &AtomicUsize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let app = OpenApp::wait(cx).await?;
    app.draw(cx)?;
    let opened = milliseconds(started);
    app.wait_until_ready(is_synced, cx).await?;
    let ready = milliseconds(started);

    let idle_memory = mean_memory(cx).await?;
    let open_note = app.open_notes(&plan.notes, cx).await?;
    let scroll = app.scroll(cx).await?;
    let search = app.search(&plan.queries, cx).await?;
    let keystroke = app.write(cx).await?;
    app.wait_until_ready(is_synced, cx).await?;
    let used_memory = mean_memory(cx).await?;
    // The next start opens the tabs of this one again.
    app.close_tab(cx).await?;

    let measurement = Measurement {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        is_optimized: !cfg!(debug_assertions),
        opened,
        ready,
        idle_memory,
        used_memory,
        peak_memory: peak.load(Ordering::Relaxed),
        open_note,
        search,
        scroll,
        keystroke,
    };
    println!("{}", serde_json::to_string(&measurement)?);
    Ok(())
}

fn milliseconds(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1_000.
}

fn memory() -> Option<usize> {
    memory_stats::memory_stats().map(|memory| memory.physical_mem)
}

fn watch_peak() -> Arc<AtomicUsize> {
    let peak = Arc::new(AtomicUsize::new(0));
    let seen = peak.clone();
    thread::spawn(move || {
        loop {
            seen.fetch_max(memory().unwrap_or_default(), Ordering::Relaxed);
            thread::sleep(SAMPLE);
        }
    });
    peak
}

async fn mean_memory(cx: &AsyncApp) -> anyhow::Result<f64> {
    cx.background_executor().timer(REST).await;
    let (started, mut sum, mut count) = (Instant::now(), 0., 0.);
    while started.elapsed() < MEMORY_TIME {
        sum += memory().context("the system does not tell the memory")? as f64;
        count += 1.;
        cx.background_executor().timer(SAMPLE).await;
    }
    Ok(sum / count)
}

async fn wait_for<T>(
    what: &str,
    cx: &mut AsyncApp,
    mut look: impl FnMut(&mut App) -> Option<T>,
) -> anyhow::Result<T> {
    let started = Instant::now();
    loop {
        if let Some(found) = cx.update(&mut look) {
            return Ok(found);
        }
        if started.elapsed() > PATIENCE {
            bail!("waited in vain for {what}");
        }
        cx.background_executor().timer(LOOK).await;
    }
}

struct OpenApp {
    window: WindowHandle<Shell>,
    workspace: Entity<Workspace>,
}

impl OpenApp {
    async fn wait(cx: &mut AsyncApp) -> anyhow::Result<Self> {
        wait_for("the vault", cx, |cx| {
            let window = cx.windows().first()?.downcast::<Shell>()?;
            let workspace = window.read(cx).ok()?.workspace()?.clone();
            Some(Self { window, workspace })
        })
        .await
    }

    fn update<R>(
        &self,
        cx: &mut AsyncApp,
        update: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> anyhow::Result<R> {
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| update(workspace, window, cx))
        })
    }

    fn draw(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    }

    /// Like a frame of the window, which keeps the views that did not change.
    fn draw_changes(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| window.draw(cx).clear(cx))
    }

    /// An action reaches what has the focus only after that was drawn.
    fn act(&self, action: impl Action, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.draw(cx)?;
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(action), cx);
        })
    }

    async fn wait_until_ready(&self, is_synced: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
        wait_for("the indexes and sync", cx, |cx| {
            let vault = self.workspace.read(cx).vault().clone();
            let open = vault.read(cx);
            let sync = VaultSync::of_config(open.config(), cx);
            let summary = sync.and_then(|sync| sync.read(cx).summary());
            let is_up_to_date = summary.is_some_and(|summary| summary.text == SYNCED);
            let has_text = open.search().read(cx).waiting() == 0;
            let index = LiveIndex::existing(&vault, cx)?.read(cx).snapshot()?;
            (has_text && index.waiting() == 0 && (is_up_to_date || !is_synced)).then_some(())
        })
        .await
    }

    async fn close_tab(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.act(CloseTab, cx)?;
        wait_for("the tab to close", cx, |cx| {
            let pane = self.workspace.read(cx).pane().read(cx);
            pane.active_path().is_none().then_some(())
        })
        .await?;
        self.draw(cx)
    }

    /// The last note stays open.
    async fn open_notes(&self, notes: &[String], cx: &mut AsyncApp) -> anyhow::Result<Vec<f64>> {
        let mut times = Vec::new();
        for (index, note) in notes.iter().enumerate() {
            if index > 0 {
                self.close_tab(cx).await?;
            }
            let path = VaultPath::parse(note)?;
            let started = Instant::now();
            self.update(cx, |workspace, window, cx| {
                workspace.open_path(path, None, window, cx);
            })?;
            wait_for("a note", cx, |cx| {
                let pane = self.workspace.read(cx).pane().read(cx);
                pane.active_note().map(|_| ())
            })
            .await?;
            self.draw(cx)?;
            times.push(milliseconds(started));
        }
        Ok(times)
    }

    async fn search(&self, queries: &[String], cx: &mut AsyncApp) -> anyhow::Result<Vec<f64>> {
        let search = self.update(cx, |workspace, window, cx| {
            workspace.show_panel(VaultSearch::ID, window, cx);
            workspace.panel::<VaultSearch>()
        })?;
        let search = search.context("the search has no panel")?;
        let mut times = Vec::new();
        for query in queries {
            let started = Instant::now();
            cx.update(|cx| search.update(cx, |search, cx| search.set_query(query, cx)));
            wait_for("the results of a search", cx, |cx| {
                (!search.read(cx).matches().is_empty()).then_some(())
            })
            .await?;
            self.draw(cx)?;
            times.push(milliseconds(started));
            cx.update(|cx| search.update(cx, |search, cx| search.set_query("", cx)));
            wait_for("an empty search", cx, |cx| {
                search.read(cx).matches().is_empty().then_some(())
            })
            .await?;
        }
        Ok(times)
    }

    /// The time of each frame while the open note scrolls down and back up again.
    async fn scroll(&self, cx: &mut AsyncApp) -> anyhow::Result<Vec<f64>> {
        let editor = self.update(cx, |workspace, _, cx| {
            let note = workspace.pane().read(cx).active_note();
            let note = note.context("no note is open")?;
            anyhow::Ok(note.read(cx).editor().clone())
        })??;
        let mut times = Vec::new();
        for step in [SCROLL_STEP, -SCROLL_STEP] {
            for _ in 0..SCROLLED_FRAMES {
                let started = Instant::now();
                cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_by(step, cx)));
                self.draw_changes(cx)?;
                times.push(milliseconds(started));
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            }
        }
        Ok(times)
    }

    /// Types in the middle of the open note, and takes it back so that the vault stays the same.
    async fn write(&self, cx: &mut AsyncApp) -> anyhow::Result<Vec<f64>> {
        let note = self.update(cx, |workspace, window, cx| {
            let note = workspace.pane().read(cx).active_note();
            let note = note.context("no note is open")?;
            let editor = note.read(cx).editor().clone();
            editor.update(cx, |editor, cx| {
                let middle = editor.buffer().read(cx).snapshot().len() / 2;
                editor.set_selections(Selection::caret(middle), cx);
            });
            window.focus(&editor.focus_handle(cx), cx);
            anyhow::Ok(note)
        })??;
        self.draw(cx)?;
        let text = |cx: &mut AsyncApp| {
            cx.update(|cx| {
                let document = note.read(cx).document().read(cx);
                document.buffer().read(cx).snapshot().to_string()
            })
        };
        let before = text(cx);
        let mut times = Vec::new();
        for _ in 0..TYPED_TIMES {
            for letter in TYPED.chars() {
                let key = match letter {
                    ' ' => "space".to_owned(),
                    letter => letter.to_string(),
                };
                times.push(self.press(&key, cx)?);
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            }
            ensure!(text(cx) != before, "the keys did not reach the note");
            for _ in TYPED.chars() {
                self.press("backspace", cx)?;
            }
        }
        ensure!(text(cx) == before, "the note is not as it was");
        wait_for("the note to be saved", cx, |cx| {
            let document = note.read(cx).document().read(cx);
            (!document.is_unsaved(cx)).then_some(())
        })
        .await?;
        Ok(times)
    }

    /// The time until the frame after the key is complete.
    fn press(&self, key: &str, cx: &mut AsyncApp) -> anyhow::Result<f64> {
        let key = Keystroke {
            key: key.into(),
            ..Keystroke::default()
        };
        AnyWindowHandle::from(self.window).update(cx, |_, window, cx| {
            let started = Instant::now();
            window.dispatch_keystroke(key, cx);
            window.draw(cx).clear(cx);
            milliseconds(started)
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_client::Method;

    use super::*;

    #[test]
    fn a_folder_of_a_person_is_not_measured() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("Vault")).unwrap();
        assert!(run(folder.path().to_owned(), None).is_err());
        assert!(!folder.path().join("data").exists());
    }

    #[test]
    fn a_measured_app_reaches_no_other_server() {
        for port in [None, Some(4_000)] {
            for url in [
                "https://example.org/events",
                "http://127.0.0.1:40001/events",
            ] {
                let request = Request {
                    method: Method::Get,
                    url: url.to_owned(),
                    headers: Vec::new(),
                    body: None,
                    timeout: Duration::from_secs(1),
                };
                let refused = local_services(port).transport.send(request).err();
                assert!(refused.unwrap().to_string().contains("offline"));
            }
        }
    }
}
