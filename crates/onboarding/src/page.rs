use std::{
    env, mem,
    path::{Path, PathBuf},
};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, PathPromptOptions, SharedString,
    Subscription, Task, Window, WindowHandle,
};
use language::{Text, tr};
use rustc_hash::FxHashSet;
use settings::ColorScheme;
use ui::{TextField, TextFieldEvent};
use workspace::{AppStore, Shell, open_vault, show_start_in};

use crate::{
    account::{Account, Accounts, Door, Pages, Start},
    after_opening::AfterOpening,
    folder::{Contents, CreateError, Item, create, place},
    motion::Step,
    pieces::Paper,
};

const FIRST_NAME: Text = tr!("My Notes");

/// The page of a window without a vault.
pub(crate) struct Page {
    pub(crate) stage: Stage,
    pub(crate) step: Step,
    pub(crate) name: Entity<TextField>,
    /// The folder that a new vault goes into.
    pub(crate) parent: PathBuf,
    pub(crate) wants_sync: bool,
    pub(crate) account: Option<Account>,
    /// What happens in the vault that the account opens.
    after: AfterOpening,
    pub(crate) scheme: ColorScheme,
    /// How a note looks in the light and in the dark.
    pub(crate) papers: [Paper; 2],
    pub(crate) problem: Option<SharedString>,
    task: Task<()>,
    /// The dialog for a folder. When it is cancelled, `task` goes on.
    choosing: Task<()>,
    /// Has the focus where there is nothing to type, so that Enter goes on.
    pub(crate) focus: FocusHandle,
    _submit: Subscription,
}

pub(crate) enum Stage {
    /// The first page, or the vaults of the last times.
    Start,
    /// The ways to a first vault without an account.
    Local,
    /// A new folder.
    Create,
    /// The screen that the account shows.
    Account,
    /// A folder that is there. It has no contents until they were read.
    Folder {
        folder: PathBuf,
        contents: Option<Contents>,
        /// The names of what the person does not want to see.
        hidden: FxHashSet<String>,
        uses_obsidian_settings: bool,
    },
    /// Before the first vault, the question whether it is light or dark.
    Scheme {
        folder: PathBuf,
        after: AfterOpening,
        /// The screen that it came from, with what the person chose there.
        before: Box<Stage>,
    },
}

/// Next to the latest vault, or else where people keep documents.
pub fn usual_place(cx: &App) -> PathBuf {
    let latest = AppStore::state(cx).vaults.first();
    let beside = latest.and_then(|vault| vault.path.parent());
    beside.map(Path::to_owned).unwrap_or_else(|| {
        let home = env::home_dir().unwrap_or_default();
        let documents = home.join(tr!("Documents").as_str());
        if documents.is_dir() { documents } else { home }
    })
}

impl Page {
    pub(crate) fn new(
        failure: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        AfterOpening::forget(window.window_handle().window_id(), cx);
        Pages::add(cx.weak_entity(), window.window_handle(), cx);
        show_start_in(ColorScheme::default(), window, cx);
        let name = cx.new(|cx| TextField::new(tr!("Vault Name"), window, cx));
        let submit = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Submitted => this.create(window, cx),
            TextFieldEvent::Changed => {
                this.problem = None;
                cx.notify();
            }
            TextFieldEvent::Cancelled => this.go_back(window, cx),
            TextFieldEvent::Blurred => {}
        });
        Self {
            stage: Stage::Start,
            step: Step::default(),
            name,
            parent: usual_place(cx),
            wants_sync: false,
            account: None,
            after: AfterOpening::default(),
            scheme: ColorScheme::default(),
            papers: [false, true].map(Paper::new),
            problem: failure,
            task: Task::ready(()),
            choosing: Task::ready(()),
            focus: cx.focus_handle(),
            _submit: submit,
        }
    }

    pub(crate) fn is_first(cx: &App) -> bool {
        AppStore::state(cx).vaults.is_empty()
    }

    /// Whether the first page has the ways without an account behind a choice.
    pub(crate) fn has_sync(cx: &App) -> bool {
        cx.has_global::<Accounts>()
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_screen(window, cx);
        self.step.turn_back();
    }

    fn leave_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_local = match mem::replace(&mut self.stage, Stage::Start) {
            Stage::Scheme { before, .. } => {
                self.choose_scheme(ColorScheme::default(), window, cx);
                if matches!(*before, Stage::Create) {
                    window.focus(&self.name.focus_handle(cx), cx);
                }
                return self.show(*before, cx);
            }
            Stage::Account => {
                let went_back = self.account.clone();
                if went_back.is_some_and(|account| (account.go_back)(window, cx)) {
                    return self.show(Stage::Account, cx);
                }
                return self.leave_account(cx);
            }
            Stage::Create | Stage::Folder { .. } if self.account.is_some() => {
                if let Some(account) = self.account.clone() {
                    (account.come_back)(cx);
                }
                return self.show(Stage::Account, cx);
            }
            Stage::Start | Stage::Local => false,
            Stage::Create | Stage::Folder { .. } => true,
        };
        let stage = match is_local && Self::is_first(cx) && Self::has_sync(cx) {
            true => Stage::Local,
            false => Stage::Start,
        };
        self.show(stage, cx);
    }

    /// Whether a link may take the place of what shows.
    pub(crate) fn is_free(&self) -> bool {
        matches!(self.stage, Stage::Start | Stage::Local)
    }

    pub(crate) fn enter(&mut self, door: Door, window: &mut Window, cx: &mut Context<Self>) {
        let start = Start(cx.weak_entity());
        self.account = Some(Accounts::enter(door, start, window, cx));
        self.show(Stage::Account, cx);
    }

    pub(crate) fn leave_account(&mut self, cx: &mut Context<Self>) {
        self.account = None;
        self.show(Stage::Start, cx);
    }

    pub(crate) fn open_from_account(
        &mut self,
        folder: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        open(folder, mem::take(&mut self.after), window, cx);
    }

    pub(crate) fn choose_scheme(
        &mut self,
        scheme: ColorScheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.scheme = scheme;
        show_start_in(scheme, window, cx);
        cx.notify();
    }

    pub(crate) fn show(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.stage = stage;
        self.step.go_on();
        self.problem = None;
        self.task = Task::ready(());
        self.choosing = Task::ready(());
        cx.notify();
    }

    fn fail(&mut self, problem: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.problem = Some(problem.into());
        cx.notify();
    }

    pub(crate) fn start_creating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wants_sync = self.account.is_some();
        self.show(Stage::Create, cx);
        self.name.update(cx, |name, cx| {
            name.set_text(FIRST_NAME.as_str(), cx);
            name.select(0..FIRST_NAME.as_str().len(), cx);
        });
        let field = self.name.focus_handle(cx);
        window.focus(&field, cx);
    }

    /// Asks for a folder and hands it to `then`.
    fn choose(
        &mut self,
        prompt: Text,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        self.choosing = cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        then(this, path, window, cx);
                    }
                }
                Ok(Err(error)) => this.fail(error.to_string(), cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        });
    }

    pub(crate) fn choose_parent(&mut self, window: &Window, cx: &mut Context<Self>) {
        let then =
            |this: &mut Self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
                window.focus(&this.name.focus_handle(cx), cx);
                this.parent = folder;
                this.problem = None;
                cx.notify();
            };
        self.choose(tr!("Choose"), then, window, cx);
    }

    pub(crate) fn choose_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.choose(tr!("Choose"), Self::look_into, window, cx);
    }

    /// Opens a folder that is a vault already, and says what is in any other one.
    fn look_into(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.wants_sync = self.account.is_some();
        self.show(
            Stage::Folder {
                folder: folder.clone(),
                contents: None,
                hidden: FxHashSet::default(),
                uses_obsidian_settings: true,
            },
            cx,
        );
        let read = {
            let folder = folder.clone();
            cx.background_spawn(async move { Contents::read(&folder) })
        };
        self.task = cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| {
                if read.is_vault {
                    open(folder, AfterOpening::default(), window, cx);
                } else if let Stage::Folder { contents, .. } = &mut this.stage {
                    *contents = Some(read);
                    cx.notify();
                }
            })
            .ok();
        });
    }

    pub(crate) fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Create) {
            return;
        }
        let folder = match place(&self.parent, &self.name.read(cx).text(cx)) {
            Ok(folder) => folder,
            Err(problem) => return self.fail(problem.to_string(), cx),
        };
        let after = AfterOpening {
            adds_welcome_note: true,
            ..AfterOpening::default()
        };
        self.problem = None;
        let created: Task<Result<PathBuf, CreateError>> = cx.background_spawn(async move {
            create(&folder)?;
            Ok(folder)
        });
        self.task = cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            this.update_in(cx, |this, window, cx| match created {
                Ok(folder) => this.go_on(folder, after, window, cx),
                Err(problem) => this.fail(problem.to_string(), cx),
            })
            .ok();
        });
    }

    pub(crate) fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Folder {
            folder,
            contents: Some(contents),
            hidden,
            uses_obsidian_settings,
        } = &self.stage
        else {
            return;
        };
        let items = contents.items.iter();
        let hidden_items = items.filter(|item| hidden.contains(&item.name));
        let after = AfterOpening {
            adds_welcome_note: contents.is_empty,
            uses_obsidian_settings: contents.is_obsidian && *uses_obsidian_settings,
            excluded: hidden_items.map(Item::pattern).collect(),
            ..AfterOpening::default()
        };
        self.go_on(folder.clone(), after, window, cx);
    }

    /// Opens the vault, after the question that comes before the first one.
    fn go_on(
        &mut self,
        folder: PathBuf,
        after: AfterOpening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The settings of Obsidian bring a look.
        if Self::is_first(cx) && !after.uses_obsidian_settings {
            let before = Box::new(mem::replace(&mut self.stage, Stage::Start));
            let scheme = Stage::Scheme {
                folder,
                after,
                before,
            };
            self.show(scheme, cx);
            window.focus(&self.focus, cx);
        } else {
            self.finish(folder, after, window, cx);
        }
    }

    /// Opens the vault, after the account got it when the person wants that.
    fn finish(
        &mut self,
        folder: PathBuf,
        after: AfterOpening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.account.clone().filter(|_| self.wants_sync) {
            Some(account) => {
                self.after = after;
                self.show(Stage::Account, cx);
                (account.connect)(folder, window, cx);
            }
            None => {
                let after = AfterOpening {
                    opens_sync: self.wants_sync,
                    ..after
                };
                open(folder, after, window, cx);
            }
        }
    }

    pub(crate) fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Stage::Scheme { folder, after, .. } = &self.stage {
            let folder = folder.clone();
            let after = AfterOpening {
                color_scheme: self.scheme,
                ..after.clone()
            };
            self.finish(folder, after, window, cx);
        }
    }

    pub(crate) fn set_shown(&mut self, name: &str, is_shown: bool, cx: &mut Context<Self>) {
        if let Stage::Folder { hidden, .. } = &mut self.stage {
            match is_shown {
                true => hidden.remove(name),
                false => hidden.insert(name.to_owned()),
            };
            cx.notify();
        }
    }

    pub(crate) fn set_all_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if let Stage::Folder {
            contents: Some(contents),
            hidden,
            ..
        } = &mut self.stage
        {
            hidden.clear();
            if !is_shown {
                hidden.extend(contents.items.iter().map(|item| item.name.clone()));
            }
            cx.notify();
        }
    }
}

pub(crate) fn open(folder: PathBuf, after: AfterOpening, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let window: Option<WindowHandle<Shell>> = window.window_handle().downcast();
    after.expect(id, cx);
    cx.defer(move |cx| {
        open_vault(folder, window, cx);
        let is_free =
            window.and_then(|window| window.read_with(cx, |shell, _| shell.is_free()).ok());
        if is_free.unwrap_or(true) {
            AfterOpening::forget(id, cx);
        }
    });
}
