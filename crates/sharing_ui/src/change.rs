use gpui::{App, Context, SharedString, Task, WeakEntity};
use sync_client::{Result, VaultFiles};
use sync_ui::VaultSync;

/// One change of who shares the vault at a time, and why the last one did not work.
pub(crate) struct Change {
    sync: WeakEntity<VaultSync>,
    problem: Option<SharedString>,
    is_running: bool,
}

impl Change {
    pub fn new(sync: WeakEntity<VaultSync>) -> Self {
        Self {
            sync,
            problem: None,
            is_running: false,
        }
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    pub fn is_running(&self) -> bool {
        self.is_running
    }

    /// Asks the server for a change, and does `then` once everyone sees it, also when the view that
    /// asked is gone by then.
    pub fn run<R: Send + 'static>(
        &mut self,
        change: impl FnOnce(&VaultFiles) -> Result<R> + Send + 'static,
        then: impl FnOnce(R, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.start(|sync, cx| sync.change_sharing(change, cx), then, cx);
    }

    /// Like [`Change::run`], for a change of who may open a path.
    pub fn run_after_renames<R: Send + 'static>(
        &mut self,
        change: impl FnOnce(&VaultFiles) -> Result<R> + Send + 'static,
        then: impl FnOnce(R, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.start(|sync, cx| sync.change_access(change, cx), then, cx);
    }

    fn start<R: 'static>(
        &mut self,
        change: impl FnOnce(&mut VaultSync, &mut Context<VaultSync>) -> Task<Result<R, SharedString>>,
        then: impl FnOnce(R, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(sync) = self.sync.upgrade().filter(|_| !self.is_running()) else {
            return;
        };
        self.problem = None;
        let changed = sync.update(cx, change);
        self.is_running = true;
        cx.spawn(async move |this, cx| {
            let changed = changed.await;
            let (result, problem) = match changed {
                Ok(result) => (Some(result), None),
                Err(problem) => (None, Some(problem)),
            };
            this.update(cx, |this, cx| {
                this.is_running = false;
                this.problem = problem;
                cx.notify();
            })
            .ok();
            if let Some(result) = result {
                cx.update(|cx| then(result, cx));
            }
        })
        .detach();
        cx.notify();
    }
}
