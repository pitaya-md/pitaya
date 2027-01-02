//! The way from the key of a Notion account to the pages that come from it. What follows is the same as
//! for an archive.

use language::{Text, long_date, tr};
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, AsyncApp, Context, DismissEvent, Div, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div,
};
use jiff::tz::TimeZone;
use notion::Account;
use notion_client::{Choice, Client, Download, Error, Imports, Item, Progress, Unfinished};
use settings_ui::{ChoiceCard, DialogHeader};
use ui::{
    Button, ButtonVariant, Label, ModalKind, PasswordField, Spinner, TextField, TextFieldEvent,
    dialog_buttons, dialog_footer, rems_from_px,
};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use super::{
    APP, CONNECTIONS, NotionServices, Pages, TITLE, bring, choose_archive, connections_button,
    earlier_folder, outcome,
    page_tree::{ChoiceChanged, PageTree},
    services::discard,
    steps, synced_line,
};
use crate::{
    job::{Job, Phase},
    outcome::{Advice, Outcome},
    parts::{folder_field, frame, heading, labeled_folder, muted, problem_line, typed_folder},
};

const UNNAMED: Text = tr!("Your Notion workspace");
const NOTHING_SHARED: Text = tr!(
    "This key reaches no page. In the Content access tab of your connection, choose Edit access \
     and mark the pages to import."
);

/// Asks what to import from: an export, an account, or what an account did not finish.
pub(crate) fn start(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let Some(services) = cx.try_global::<NotionServices>().cloned() else {
        return choose_archive(workspace, window, cx);
    };
    let imports = services.imports.clone();
    let waiting = cx.background_spawn(async move { Waiting::read(&imports) });
    cx.spawn_in(window, async move |this, cx| {
        let waiting = waiting.await;
        let earlier = earlier_folder(&this, cx).await;
        this.update_in(cx, |workspace, window, cx| {
            let (vault, this) = (workspace.vault().clone(), cx.weak_entity());
            let view = cx
                .new(|cx| AccountDialog::new(services, waiting, earlier, vault, this, window, cx));
            workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
        })
        .ok();
    })
    .detach();
}

/// An import that stopped.
enum Waiting {
    Known {
        import: Unfinished,
        has_key: bool,
    },
    /// It can only be discarded.
    Unreadable(String),
}

impl Waiting {
    fn read(imports: &Imports) -> Option<Self> {
        let import = match imports.unfinished() {
            Ok(import) => import?,
            Err(error) => return Some(Self::Unreadable(error.to_string())),
        };
        let has_key = imports.key().is_ok_and(|key| key.is_some());
        Some(Self::Known { import, has_key })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Archive,
    Account,
}

/// What a key is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Begin,
    Resume,
}

enum Stage {
    Start {
        way: Way,
        waiting: Option<Waiting>,
        problem: Option<String>,
    },
    Key {
        purpose: Purpose,
        problem: Option<String>,
    },
    Pages {
        client: Arc<Client>,
        workspace: String,
        tree: Entity<PageTree>,
        _changes: Subscription,
    },
    /// Notion is asked for something.
    Busy { what: Text, progress: Arc<Progress> },
}

struct AccountDialog {
    services: NotionServices,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    key: Entity<PasswordField>,
    folder: Entity<TextField>,
    /// That of an import before.
    earlier: Option<VaultPath>,
    stage: Stage,
    focus: FocusHandle,
    _key_events: Subscription,
}

impl AccountDialog {
    fn new(
        services: NotionServices,
        waiting: Option<Waiting>,
        earlier: Option<VaultPath>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = cx.new(|cx| PasswordField::new(tr!("Key"), window, cx).placeholder("ntn_…"));
        let events = cx.subscribe_in(&key, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Submitted => this.take_key(window, cx),
            TextFieldEvent::Changed => this.forget_problem(cx),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        cx.on_release(|this, _| {
            if let Stage::Busy { progress, .. } = &this.stage {
                progress.stop();
            }
        })
        .detach();
        Self {
            folder: folder_field(APP, earlier.as_ref(), &vault, window, cx),
            earlier,
            vault,
            services,
            workspace,
            key,
            stage: Stage::Start {
                way: Way::Archive,
                waiting,
                problem: None,
            },
            focus: cx.focus_handle(),
            _key_events: events,
        }
    }

    fn forget_problem(&mut self, cx: &mut Context<Self>) {
        if let Stage::Key { problem, .. } = &mut self.stage
            && problem.take().is_some()
        {
            cx.notify();
        }
    }

    fn ask_for_key(
        &mut self,
        purpose: Purpose,
        problem: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage = Stage::Key { purpose, problem };
        window.focus(&self.key.focus_handle(cx), cx);
        cx.notify();
    }

    fn be_busy(
        &mut self,
        what: Text,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Arc<Progress> {
        let progress = Arc::new(Progress::default());
        self.stage = Stage::Busy {
            what,
            progress: progress.clone(),
        };
        window.focus(&self.focus, cx);
        cx.notify();
        progress
    }

    /// Goes back to the first question, which then knows what is not finished.
    fn restart(&mut self, problem: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let imports = self.services.imports.clone();
        let waiting = cx.background_spawn(async move { Waiting::read(&imports) });
        cx.spawn_in(window, async move |this, cx| {
            let waiting = waiting.await;
            this.update(cx, |this, cx| {
                this.stage = Stage::Start {
                    way: Way::Account,
                    waiting,
                    problem,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fail(
        &mut self,
        error: &Error,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_about_key = matches!(
            error,
            Error::KeyRefused | Error::MayNotRead | Error::OtherAccount
        );
        let problem = (!matches!(error, Error::Stopped)).then(|| error.to_string());
        match is_about_key {
            true => self.ask_for_key(purpose, problem, window, cx),
            false => self.restart(problem, window, cx),
        }
    }

    fn take_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Key { purpose, .. } = self.stage else {
            return;
        };
        let typed = self.key.read(cx).text();
        if typed.trim().is_empty() {
            return self.ask_for_key(purpose, Some(tr!("Paste the key").to_string()), window, cx);
        }
        let client = Arc::new((self.services.connect)(&typed));
        self.key.update(cx, |key, cx| key.clear(cx));
        match purpose {
            Purpose::Begin => self.look(client, window, cx),
            Purpose::Resume => self.download(client, None, window, cx),
        }
    }

    /// Asks which pages the key reaches.
    fn look(&mut self, client: Arc<Client>, window: &mut Window, cx: &mut Context<Self>) {
        let progress = self.be_busy(tr!("Looking for your pages…"), window, cx);
        let (asked, stop) = (client.clone(), progress.clone());
        let found = cx.background_spawn(async move {
            let account = asked.account(&progress)?;
            Ok((account, asked.items(&progress)?))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let found = found.and_then(|found| stop.check().map(|()| found));
            this.update_in(cx, |this, window, cx| match found {
                Ok((_, items)) if items.is_empty() => {
                    this.ask_for_key(Purpose::Begin, Some(NOTHING_SHARED.into()), window, cx);
                }
                Ok((account, items)) => {
                    let name = account.name.unwrap_or_else(|| UNNAMED.into());
                    this.choose_pages(client, name, items, window, cx);
                }
                Err(error) => this.fail(&error, Purpose::Begin, window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn choose_pages(
        &mut self,
        client: Arc<Client>,
        workspace: String,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tree = cx.new(|cx| PageTree::new(items, window, cx));
        let changes = cx.subscribe(&tree, |_, _, _: &ChoiceChanged, cx| cx.notify());
        self.stage = Stage::Pages {
            client,
            workspace,
            tree,
            _changes: changes,
        };
        cx.notify();
    }

    fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let imports = self.services.imports.clone();
        let key = cx.background_spawn(async move { imports.key() });
        cx.spawn_in(window, async move |this, cx| {
            let key = key.await;
            this.update_in(cx, |this, window, cx| match key {
                Ok(Some(key)) => {
                    let client = Arc::new((this.services.connect)(key.expose()));
                    this.download(client, None, window, cx);
                }
                Ok(None) => this.ask_for_key(Purpose::Resume, None, window, cx),
                Err(error) => {
                    this.ask_for_key(Purpose::Resume, Some(error.to_string()), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Brings the chosen pages, or goes on with those of the import that is not finished.
    fn download(
        &mut self,
        client: Arc<Client>,
        choice: Option<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let purpose = match choice {
            Some(_) => Purpose::Begin,
            None => Purpose::Resume,
        };
        let folder = match typed_folder(&self.folder, self.earlier.as_ref(), &self.vault, cx) {
            Ok(folder) => folder,
            Err(problem) => return self.restart(Some(problem), window, cx),
        };
        let progress = self.be_busy(tr!("Asking Notion…"), window, cx);
        let imports = self.services.imports.clone();
        let begun = cx.background_spawn({
            let (client, imports) = (client.clone(), imports.clone());
            async move {
                match choice {
                    Some(choice) => imports.begin(&client, choice, &progress),
                    None => imports.resume(&client, &progress),
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let begun = begun.await;
            this.update_in(cx, |this, window, cx| {
                let download = match begun {
                    Ok(download) => download,
                    Err(error) => return this.fail(&error, purpose, window, cx),
                };
                let progress = Arc::new(Progress::default());
                let phase = Phase::Pages(progress.clone());
                let run = async move |job: Job, cx: &mut AsyncApp| {
                    run(job, client, download, imports, folder, progress, cx).await
                };
                match Job::start(APP, phase, &this.vault, this.workspace.clone(), run, cx) {
                    Ok(()) => cx.emit(DismissEvent),
                    Err(problem) => this.restart(Some(problem), window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Changes what is not finished, and shows the first question again.
    fn change_waiting(
        &mut self,
        change: fn(&Imports) -> notion_client::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let imports = self.services.imports.clone();
        let changed = cx.background_spawn(async move { change(&imports) });
        cx.spawn_in(window, async move |this, cx| {
            let problem = changed.await.err().map(|error| error.to_string());
            this.update_in(cx, |this, window, cx| this.restart(problem, window, cx))
                .ok();
        })
        .detach();
    }

    fn use_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
        self.workspace
            .update(cx, |workspace, cx| choose_archive(workspace, window, cx))
            .ok();
    }

    fn button(
        id: &'static str,
        label: Text,
        variant: ButtonVariant,
        press: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        let button = Button::new(id, label)
            .variant(variant)
            .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)));
        div().debug_selector(|| id.to_owned()).child(button)
    }

    fn cancel_button(cx: &Context<Self>) -> Div {
        let close = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.emit(DismissEvent);
        Self::button(
            "notion.cancel",
            tr!("Cancel"),
            ButtonVariant::Ghost,
            close,
            cx,
        )
    }

    fn start_part(&self, way: Way, cx: &Context<Self>) -> Div {
        let card = |id: &'static str, title: Text, description: Text, own: Way| {
            let this = cx.weak_entity();
            ChoiceCard::new(id, title, description, way == own).on_choose(move |_, cx| {
                this.update(cx, |this, cx| {
                    if let Stage::Start { way, .. } = &mut this.stage {
                        *way = own;
                        cx.notify();
                    }
                })
                .ok();
            })
        };
        let go_on = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Stage::Start { way, .. } = this.stage {
                match way {
                    Way::Archive => this.use_archive(window, cx),
                    Way::Account => this.ask_for_key(Purpose::Begin, None, window, cx),
                }
            }
        };
        column()
            .child(card(
                "notion.archive",
                tr!("An export file"),
                tr!(
                    "A zip that Notion makes, best as HTML. Needs no key, and is the quickest \
                     way for a large workspace."
                ),
                Way::Archive,
            ))
            .child(card(
                "notion.account",
                tr!("Your Notion account"),
                tr!(
                    "Also brings the views of databases with their filters and sorting, exact \
                     dates, and the text of formulas. Needs a key that you create in Notion."
                ),
                Way::Account,
            ))
            .child(
                dialog_buttons()
                    .child(Self::cancel_button(cx))
                    .child(Self::button(
                        "notion.next",
                        tr!("Continue"),
                        ButtonVariant::Default,
                        go_on,
                        cx,
                    )),
            )
    }

    fn waiting_part(&self, waiting: &Waiting, cx: &Context<Self>) -> Div {
        let discard = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.change_waiting(Imports::discard, window, cx);
        };
        let discard = Self::button(
            "notion.discard",
            tr!("Discard"),
            ButtonVariant::Ghost,
            discard,
            cx,
        );
        let (import, has_key) = match waiting {
            Waiting::Known { import, has_key } => (import, *has_key),
            Waiting::Unreadable(error) => {
                return column()
                    .child(heading(tr!("An import that cannot continue")))
                    .child(muted(error.clone(), cx))
                    .child(dialog_buttons().child(discard));
            }
        };
        let title = match &import.workspace {
            Some(name) => tr!("The import of “{name}” is not finished"),
            None => tr!("Your import from Notion is not finished").to_string(),
        };
        let began = import.began.to_zoned(TimeZone::system());
        let day = long_date(began.month().unsigned_abs(), began.day().unsigned_abs());
        let began = tr!("{day} at {time}", time = began.strftime("%H:%M"));
        let text = tr!(
            "It began on {began}. What came so far is on this computer, outside of your vault. \
             It goes away after a week without use, and the key with it."
        );
        let forget = has_key.then(|| {
            let forget = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.change_waiting(Imports::forget_key, window, cx);
            };
            Self::button(
                "notion.forget-key",
                tr!("Forget Key"),
                ButtonVariant::Ghost,
                forget,
                cx,
            )
        });
        let archive = Self::button(
            "notion.use-archive",
            tr!("Use an Export File…"),
            ButtonVariant::Ghost,
            Self::use_archive,
            cx,
        );
        let resume = Self::button(
            "notion.resume",
            tr!("Continue"),
            ButtonVariant::Default,
            Self::resume,
            cx,
        );
        column()
            .child(heading(title))
            .child(muted(text, cx))
            .child(labeled_folder(&self.folder))
            .child(dialog_footer(
                Some(archive),
                dialog_buttons()
                    .children(forget)
                    .child(discard)
                    .child(resume),
            ))
    }

    fn key_part(&self, purpose: Purpose, problem: Option<&str>, cx: &Context<Self>) -> Div {
        const STEPS: [Text; 4] = [
            tr!("Open your connections in Notion and create one with the method API token."),
            tr!(
                "In its Configuration tab, leave only Read content on, and user information \
                 without email addresses."
            ),
            tr!(
                "In its Content access tab, choose Edit access and mark the pages to import. \
                 Those inside of them come too."
            ),
            tr!("Copy the token from the Configuration tab and paste it here."),
        ];
        let about = match purpose {
            Purpose::Begin => {
                tr!(
                    "Pitaya asks Notion for your pages with a key. It only reads, and only what \
                     you share with it:"
                )
            }
            Purpose::Resume => tr!("To go on, paste the key of the same connection again."),
        };
        let other = tr!(
            "Only an owner of the workspace can create a connection. A personal access token \
             works too, but it reaches everything that you can see."
        );
        let kept = tr!(
            "The key stays in the keychain of this computer until the import ends, and goes only \
             to Notion."
        );
        let is_new = purpose == Purpose::Begin;
        let help = column()
            .child(muted(about, cx))
            .children(is_new.then(|| steps(&STEPS)))
            .children(is_new.then(|| {
                let button = connections_button(tr!("Open Connections in Notion"));
                div().flex().child(button)
            }))
            .children(is_new.then(|| muted(other, cx)));
        column()
            .min_h_0()
            .child(div().id("help").min_h_0().overflow_y_scroll().child(help))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(6.))
                    .child(Label::new(tr!("Key")))
                    .child(
                        div()
                            .debug_selector(|| "notion.key".to_owned())
                            .child(self.key.clone()),
                    ),
            )
            .child(muted(kept, cx))
            .children(problem.map(|problem| problem_line(problem, cx)))
            .child(
                dialog_buttons()
                    .child(Self::cancel_button(cx))
                    .child(Self::button(
                        "notion.use-key",
                        tr!("Continue"),
                        ButtonVariant::Default,
                        Self::take_key,
                        cx,
                    )),
            )
    }

    fn pages_part(&self, workspace: &str, tree: &Entity<PageTree>, cx: &mut Context<Self>) -> Div {
        let start = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let Stage::Pages { client, tree, .. } = &this.stage else {
                return;
            };
            let folder = typed_folder(&this.folder, this.earlier.as_ref(), &this.vault, cx);
            if let (Some(choice), Ok(_)) = (tree.read(cx).choice(), folder) {
                let client = client.clone();
                this.download(client, Some(choice), window, cx);
            }
        };
        let links = tr!(
            "A link to a page that you leave out will still lead to Notion. You can go on \
             working while the pages come. If you cancel, those that are here become notes, and \
             Import from Notion can go on with the rest for a week."
        );
        let problem = typed_folder(&self.folder, self.earlier.as_ref(), &self.vault, cx).err();
        column()
            .child(heading(workspace))
            .child(tree.clone())
            .child(labeled_folder(&self.folder))
            .child(muted(format!("{} {links}", tree.read(cx).summary()), cx))
            .children(synced_line(
                tr!("what you choose").as_str(),
                &self.vault,
                cx,
            ))
            .children(problem.map(|problem| problem_line(&problem, cx)))
            .child(
                dialog_buttons()
                    .child(Self::cancel_button(cx))
                    .child(Self::button(
                        "notion.download",
                        tr!("Import"),
                        ButtonVariant::Default,
                        start,
                        cx,
                    )),
            )
    }

    fn busy_part(what: Text, progress: &Arc<Progress>) -> Div {
        let stopped = progress.clone();
        let stop = Button::new("stop", tr!("Stop"))
            .variant(ButtonVariant::Secondary)
            .on_click(move |_, _, _| stopped.stop());
        let working = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Spinner::new("asking", what))
            .child(Label::new(what));
        column()
            .debug_selector(|| "notion.busy".to_owned())
            .child(working)
            .child(dialog_buttons().child(stop))
    }
}

fn column() -> Div {
    div().flex().flex_col().gap(rems_from_px(14.))
}

/// Downloads the pages and writes them into the vault. When the person cancels, those that are here
/// still become notes, and the rest waits. When the vault closes, all of them wait.
async fn run(
    job: Job,
    client: Arc<Client>,
    download: Download,
    imports: Arc<Imports>,
    folder: VaultPath,
    progress: Arc<Progress>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Outcome> {
    let is_key_kept = download.is_key_kept;
    let read = cx.background_spawn(async move {
        let (summary, stopped) = download.run(&client, &progress);
        Account::read(download, &summary, stopped, TimeZone::system())
    });
    let account = read.await?;
    job.vault()?;
    let progress = Arc::new(import::Progress::default());
    job.show(Phase::Files(progress.clone()), cx);
    let import = bring(
        &job,
        Pages::Account(Box::new(account)),
        folder,
        progress,
        cx,
    )
    .await?;
    let mut outcome = outcome(&import, true);
    if import.stopped.is_none() {
        outcome.advice = Some(Advice {
            text: tr!(
                "Pitaya does not keep your key after the import. If you do not need the \
                 connection any more, delete it in Notion."
            ),
            label: tr!("Open Connections in Notion"),
            address: CONNECTIONS,
        });
        outcome.notes.extend(discard(imports, cx).await);
        return Ok(outcome);
    }
    let later = tr!(
        "Import from Notion goes on with what is missing. What was downloaded waits for a week, \
         outside of your vault."
    );
    outcome.notes.push(later.into());
    if !is_key_kept {
        let asked = tr!("Your keychain did not take the key, so you will be asked for it.");
        outcome.notes.push(asked.into());
    }
    Ok(outcome)
}

impl EventEmitter<DismissEvent> for AccountDialog {}

impl Focusable for AccountDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AccountDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match &self.stage {
            Stage::Start {
                way,
                waiting,
                problem,
            } => {
                let part = match waiting {
                    Some(waiting) => self.waiting_part(waiting, cx),
                    None => self.start_part(*way, cx),
                };
                let problem = problem.as_deref();
                column()
                    .children(problem.map(|problem| problem_line(problem, cx)))
                    .child(part)
                    .into_any_element()
            }
            Stage::Key { purpose, problem } => self
                .key_part(*purpose, problem.as_deref(), cx)
                .into_any_element(),
            Stage::Pages {
                workspace, tree, ..
            } => {
                let (workspace, tree) = (workspace.clone(), tree.clone());
                self.pages_part(&workspace, &tree, cx).into_any_element()
            }
            Stage::Busy { what, progress } => Self::busy_part(*what, progress).into_any_element(),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(TITLE, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
