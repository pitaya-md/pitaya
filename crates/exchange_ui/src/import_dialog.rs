//! The dialog for an app whose notes come as they are: what comes, and into which folder.

use language::{Text, tr};
use std::sync::Arc;

use gpui::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, WeakEntity, Window, div,
};
use import::{Import, ImportError, Progress, Target};
use settings_ui::DialogHeader;
use ui::{Button, ButtonVariant, ModalKind, TextField, TextFieldEvent, rems_from_px};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::{
    apps::OtherApp,
    job::{Job, Origin, Phase},
    outcome::Outcome,
    parts::{
        buttons, folder_field, frame, labeled_folder, muted, problem_line, source_title,
        typed_folder,
    },
};

type Bring = Arc<dyn Fn(&Target) -> Result<Import, ImportError> + Send + Sync>;

/// Notes that are ready to come.
#[derive(Clone)]
pub(crate) struct Coming {
    pub app: OtherApp,
    /// What the person chose, by its name.
    pub name: String,
    pub notes: usize,
    pub others: usize,
    /// What becomes of them, in a few sentences.
    pub about: Text,
    /// A name for the folder, when none got an import before.
    pub folder: String,
    pub origin: Origin,
    pub import: Bring,
}

impl Coming {
    /// Asks where the notes go.
    pub async fn ask(self, workspace: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext) {
        let vault = workspace.read_with(cx, |workspace, _| workspace.vault().downgrade());
        let Ok(vault) = vault else {
            return;
        };
        let earlier = self.origin.earlier_folder(&vault, cx).await;
        workspace
            .update_in(cx, |workspace, window, cx| {
                let vault = workspace.vault().clone();
                let this = cx.weak_entity();
                let title = self.app.title();
                let view = cx.new(|cx| ImportDialog::new(self, earlier, vault, this, window, cx));
                workspace.open_modal(ModalKind::Dialog, title, view, window, cx);
            })
            .ok();
    }
}

struct ImportDialog {
    coming: Coming,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    folder: Entity<TextField>,
    /// That of an import before.
    earlier: Option<VaultPath>,
    problem: Option<String>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl ImportDialog {
    fn new(
        coming: Coming,
        earlier: Option<VaultPath>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = folder_field(&coming.folder, earlier.as_ref(), &vault, window, cx);
        let subscription = cx.subscribe(&folder, |this, _, event, cx| match event {
            TextFieldEvent::Submitted => this.start(cx),
            TextFieldEvent::Changed => this.show_problem(None, cx),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        Self {
            coming,
            vault,
            workspace,
            folder,
            earlier,
            problem: None,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn show_problem(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        self.problem = problem;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let folder = typed_folder(&self.folder, self.earlier.as_ref(), &self.vault, cx);
        let started = folder.and_then(|folder| {
            let progress = Arc::new(Progress::default());
            let phase = Phase::Files(progress.clone());
            let Coming {
                app,
                origin,
                import,
                ..
            } = self.coming.clone();
            let run = async move |job: Job, cx: &mut AsyncApp| {
                let target = job.target(&origin, folder, progress, cx).await?;
                let imported = cx.background_spawn(async move { import(&target) });
                Ok(Outcome::of(&imported.await?))
            };
            let workspace = self.workspace.clone();
            Job::start(app.name(), phase, &self.vault, workspace, run, cx)
        });
        match started {
            Ok(()) => cx.emit(DismissEvent),
            Err(problem) => self.show_problem(Some(problem), cx),
        }
    }

    fn choose_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
        let app = self.coming.app;
        self.workspace
            .update(cx, |workspace, cx| app.start(workspace, window, cx))
            .ok();
    }
}

impl EventEmitter<DismissEvent> for ImportDialog {}

impl Focusable for ImportDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.folder.focus_handle(cx)
    }
}

impl Render for ImportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let coming = &self.coming;
        let this = cx.weak_entity();
        let header = DialogHeader::new(coming.app.title(), move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        let change = Button::new("change", tr!("Change…"))
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, window, cx| this.choose_another(window, cx)));
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let start = Button::new("start", tr!("Import"))
            .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
        let about = tr!("The original stays as it is. You can go on working while the notes come.");
        let problem = self.problem.as_ref();
        let content = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(source_title(
                coming.app,
                coming.name.clone(),
                coming.notes,
                coming.others,
                Some(change),
                cx,
            ))
            .child(labeled_folder(&self.folder))
            .child(muted(format!("{} {about}", coming.about), cx))
            .children(problem.map(|problem| problem_line(problem, cx)))
            .child(
                buttons()
                    .child(cancel)
                    .child(div().debug_selector(|| "import.start".into()).child(start)),
            );
        frame(&self.focus, header, content)
    }
}
