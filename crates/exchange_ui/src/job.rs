//! Imports run while the person goes on working. Each vault has at most one on its way, which the
//! status bar shows. It ends with the vault.

use language::tr;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, AsyncApp, Context, Entity, EntityId, Global, Subscription, Task, WeakEntity,
    Window,
};
use import::{Progress, Record, Target, record_move};
use live_index::LiveIndex;
use settings_ui::DeviceConfig;
use ui::{ModalKind, Toast, ToastKind};
use vault::{Vault, VaultPath};
use workspace::{OpenVault, OpenVaultEvent, Workspace};

use crate::{
    from_obsidian::ThemeSteps,
    outcome::{Outcome, ResultDialog},
};

const RECORDS: &str = "import-records";
const TICK: Duration = Duration::from_millis(200);

/// What an import is doing.
pub(crate) enum Phase {
    /// It brings pages from an account.
    Pages(Arc<notion_client::Progress>),
    /// It writes files into the vault.
    Files(Arc<Progress>),
    Themes(Arc<ThemeSteps>),
}

struct Running {
    app: &'static str,
    phase: Phase,
    is_cancelled: bool,
    _tick: Task<()>,
}

/// The import of a vault that is on its way, and what came of the last one.
pub(crate) struct VaultImport {
    vault: WeakEntity<OpenVault>,
    running: Option<Running>,
    last: Option<Rc<Outcome>>,
    has_news: bool,
    /// What moved in the vault since the records were written.
    moves: Vec<(VaultPath, VaultPath)>,
    writes_moves: bool,
    _vault_events: Option<Subscription>,
}

#[derive(Default)]
struct Imports(HashMap<EntityId, Entity<VaultImport>>);

impl Global for Imports {}

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<OpenVault>(|_, _, cx| {
        let vault = cx.entity();
        VaultImport::of(&vault, cx);
    })
    .detach();
    cx.on_app_quit(|cx| {
        let imports = cx.default_global::<Imports>().0.values().cloned();
        for import in imports.collect::<Vec<_>>() {
            import.update(cx, VaultImport::cancel);
        }
        async {}
    })
    .detach();
}

impl VaultImport {
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let known = cx.default_global::<Imports>().0.get(&vault.entity_id());
        match known.cloned() {
            Some(import) => import,
            None => Self::start(vault, cx),
        }
    }

    fn start(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = vault.entity_id();
        let import = cx.new(|cx| Self {
            vault: vault.downgrade(),
            running: None,
            last: None,
            has_news: false,
            moves: Vec::new(),
            writes_moves: false,
            _vault_events: cx.has_global::<DeviceConfig>().then(|| {
                cx.subscribe(vault, |this: &mut Self, vault, event, cx| {
                    if let OpenVaultEvent::Moved { from, to } = event {
                        this.moves.push((from.clone(), to.clone()));
                        this.write_moves(&vault, cx);
                    }
                })
            }),
        });
        let imports = &mut cx.default_global::<Imports>().0;
        imports.insert(id, import.clone());
        // A vault that closes has to be free for the next window at once.
        cx.observe_release(vault, move |_, cx| {
            if let Some(import) = cx.default_global::<Imports>().0.remove(&id) {
                import.update(cx, Self::cancel);
            }
        })
        .detach();
        import
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// How far it is, in words.
    pub fn text(&self) -> Option<String> {
        let Running {
            app,
            phase,
            is_cancelled,
            ..
        } = self.running.as_ref()?;
        if *is_cancelled {
            return Some(tr!("Cancelling the Import…").to_owned());
        }
        let importing = tr!("Importing from {app}…");
        Some(match phase {
            Phase::Pages(progress) if progress.known() == 0 => importing,
            Phase::Pages(progress) => {
                let (pages, known) = (progress.pages(), progress.known());
                tr!("Downloading from {app}… {pages} of {known} found so far")
            }
            Phase::Files(progress) if progress.total() == 0 => importing,
            Phase::Files(progress) => {
                tr!(
                    "{importing} {done} of {total}",
                    done = progress.done(),
                    total = progress.total()
                )
            }
            Phase::Themes(steps) => steps.text(),
        })
    }

    /// What came of the last import, and whether nobody looked at it.
    pub fn last(&self) -> Option<(&Rc<Outcome>, bool)> {
        self.last.as_ref().map(|last| (last, self.has_news))
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.running {
            running.is_cancelled = true;
            match &running.phase {
                Phase::Pages(progress) => progress.stop(),
                Phase::Files(progress) => progress.cancel(),
                Phase::Themes(steps) => steps.cancel(),
            }
            cx.notify();
        }
    }

    pub fn show_last(
        vault: &Entity<OpenVault>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let import = Self::of(vault, cx);
        let last = import.update(cx, |this, cx| {
            this.has_news = false;
            cx.notify();
            this.last.clone()
        });
        let Some(last) = last else {
            let text = tr!("Nothing was imported since Pitaya started");
            return workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
        };
        let this = cx.weak_entity();
        let view = cx.new(|cx| ResultDialog::new(last, this, cx));
        workspace.open_modal(ModalKind::Dialog, tr!("Import"), view, window, cx);
    }

    fn write_moves(&mut self, vault: &Entity<OpenVault>, cx: &mut Context<Self>) {
        if self.writes_moves {
            return;
        }
        self.writes_moves = true;
        let vault = vault.read(cx).vault().clone();
        let device = DeviceConfig::folder(cx).to_owned();
        cx.spawn(async move |this, cx| {
            loop {
                let moves = this.update(cx, |this, _| std::mem::take(&mut this.moves));
                let moves = moves.unwrap_or_default();
                if moves.is_empty() {
                    break;
                }
                let (vault, device) = (vault.clone(), device.clone());
                let written = cx.background_spawn(async move {
                    let folder = records_of(&device, &vault)?;
                    for (from, to) in moves {
                        record_move(&folder, &from, &to)?;
                    }
                    anyhow::Ok(())
                });
                if let Err(error) = written.await {
                    log::error!("the records of imports do not know what moved: {error:#}");
                }
            }
            this.update(cx, |this, _| this.writes_moves = false).ok();
        })
        .detach();
    }
}

/// Where the records of all imports into `vault` are.
fn records_of(device: &Path, vault: &Vault) -> Result<PathBuf> {
    let id = vault.info()?.id;
    // The file with the id is in the vault, so it can have anything in it.
    let is_name = !id.is_empty()
        && id
            .bytes()
            .all(|it| it.is_ascii_alphanumeric() || it == b'-');
    anyhow::ensure!(is_name, tr!("the vault has no valid id").as_str());
    Ok(device.join(RECORDS).join(id))
}

/// Who an import comes from.
#[derive(Clone)]
pub(crate) struct Origin {
    /// The name of its records.
    pub record: &'static str,
    /// What tells this source of the app from others, if it can have more than one.
    pub source: String,
}

impl Origin {
    fn read(&self, device: Option<&Path>, vault: &Vault) -> Result<Record> {
        let Some(device) = device else {
            return Ok(Record::default());
        };
        let location = records_of(device, vault)?.join(format!("{}.jsonl", self.record));
        Ok(Record::read(&location, &self.source)?)
    }

    /// The folder that an earlier import filled, when it is still there.
    pub async fn earlier_folder(
        &self,
        vault: &WeakEntity<OpenVault>,
        cx: &mut AsyncApp,
    ) -> Option<VaultPath> {
        let vault = vault.read_with(cx, |vault, _| vault.vault().clone()).ok()?;
        let device = cx.update(device_folder);
        let origin = self.clone();
        let folder = cx.background_spawn(async move {
            let record = origin.read(device.as_deref(), &vault)?;
            let folder = record.folder().cloned();
            anyhow::Ok(folder.filter(|folder| vault.snapshot().contains(folder)))
        });
        folder.await.unwrap_or_else(|error| {
            log::warn!("the record of an import could not be read: {error:#}");
            None
        })
    }
}

fn device_folder(cx: &mut App) -> Option<PathBuf> {
    cx.has_global::<DeviceConfig>()
        .then(|| DeviceConfig::folder(cx).to_owned())
}

/// An import on its way. It does not keep the vault open.
pub(crate) struct Job {
    pub vault: WeakEntity<OpenVault>,
    import: Entity<VaultImport>,
}

impl Job {
    /// Starts `run`, unless the vault has an import on its way. What comes of it goes to the person
    /// wherever they are.
    pub fn start(
        app: &'static str,
        phase: Phase,
        vault: &Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        run: impl AsyncFnOnce(Job, &mut AsyncApp) -> Result<Outcome> + 'static,
        cx: &mut App,
    ) -> Result<(), String> {
        let import = VaultImport::of(vault, cx);
        if import.read(cx).is_running() {
            return Err(tr!("Another import into this vault is on its way").to_owned());
        }
        import.update(cx, |this, cx| {
            let tick = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            });
            this.running = Some(Running {
                app,
                phase,
                is_cancelled: false,
                _tick: tick,
            });
            cx.notify();
        });
        let job = Self {
            vault: vault.downgrade(),
            import: import.clone(),
        };
        cx.spawn(async move |cx| {
            let outcome = run(job, cx).await;
            cx.update(|cx| finish(app, outcome, &import, &workspace, cx));
        })
        .detach();
        Ok(())
    }

    /// The vault, unless it closed.
    pub fn vault(&self) -> Result<Entity<OpenVault>> {
        self.vault.upgrade().context(tr!("The vault was closed"))
    }

    pub fn show(&self, phase: Phase, cx: &mut AsyncApp) {
        self.import.update(cx, |this, cx| {
            if let Some(running) = &mut this.running {
                running.phase = phase;
                running.is_cancelled = false;
                cx.notify();
            }
        });
    }

    /// Where the import goes, once the index has read all notes of the vault.
    pub async fn target(
        &self,
        origin: &Origin,
        folder: VaultPath,
        progress: Arc<Progress>,
        cx: &mut AsyncApp,
    ) -> Result<Target> {
        let open = self.vault()?;
        let (vault, settled, device) = cx.update(|cx| {
            let index = LiveIndex::of(&open, cx);
            let settled = index.update(cx, |index, _| index.settled());
            (open.read(cx).vault().clone(), settled, device_folder(cx))
        });
        drop(open);
        let index = settled
            .await
            .context(tr!("The notes of this vault are not read"))?;
        let origin = origin.clone();
        cx.background_spawn(async move {
            let record = origin.read(device.as_deref(), &vault)?;
            Ok(Target {
                vault,
                index,
                folder,
                record,
                progress,
            })
        })
        .await
    }
}

fn finish(
    app: &'static str,
    outcome: Result<Outcome>,
    import: &Entity<VaultImport>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut App,
) {
    let outcome = outcome.map(Rc::new);
    let vault = import.update(cx, |this, cx| {
        this.running = None;
        if let Ok(outcome) = &outcome
            && outcome.has_something()
        {
            this.last = Some(outcome.clone());
            this.has_news = true;
        }
        cx.notify();
        this.vault.clone()
    });
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(error) => {
            let title = tr!("The Import from {app} Did Not Work");
            log::error!("the import from {app} did not work: {error:#}");
            let error = format!("{error:#}");
            workspace
                .update(cx, |workspace, cx| workspace.report(title, &error, cx))
                .ok();
            return;
        }
    };
    let kind = match outcome.is_whole {
        true => ToastKind::Success,
        false => ToastKind::Info,
    };
    let mut toast = Toast::new(kind, outcome.title.clone());
    if outcome.has_something() {
        let here = workspace.clone();
        toast = toast
            .until_dismissed()
            .action(tr!("See Result"), move |window, cx| {
                let Some(vault) = vault.upgrade() else {
                    return;
                };
                here.update(cx, |workspace, cx| {
                    VaultImport::show_last(&vault, workspace, window, cx);
                })
                .ok();
            });
    }
    workspace
        .update(cx, |workspace, cx| workspace.show_toast(toast, cx))
        .ok();
}
