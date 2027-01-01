//! The way from the key of a Notion account to everything that it reaches on this computer. What
//! comes then is the same as for an archive.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, AsyncWindowContext, Context, DismissEvent, Div, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
};
use jiff::tz::TimeZone;
use notion::Account;
use notion_client::{Choice, Client, Download, Error, Item, Progress, Unfinished};
use settings_ui::{ChoiceCard, DialogHeader};
use ui::{Button, ButtonVariant, Label, ModalKind, PasswordField, TextFieldEvent, rems_from_px};
use workspace::Workspace;

use super::{
    NotionServices, Origin, TITLE, choose_archive, connections_button,
    page_tree::{ChoiceChanged, PageTree},
    show, steps,
};
use crate::parts::{busy, buttons, count, frame, heading, muted, problem_line, tick};

const UNNAMED: &str = "Your Notion workspace";
const NOTHING_SHARED: &str = "This key reaches no page. In the Content access tab of your \
                              connection, choose Edit access and mark the pages to import.";

/// Asks what to import from: an export, an account, or what an account did not finish.
pub(crate) fn start(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let Some(services) = cx.try_global::<NotionServices>().cloned() else {
        return choose_archive(workspace, window, cx);
    };
    let imports = services.imports.clone();
    let waiting = cx.background_spawn(async move { Waiting::read(&imports) });
    cx.spawn_in(window, async move |this, cx| {
        let waiting = waiting.await;
        this.update_in(cx, |workspace, window, cx| {
            let this = cx.weak_entity();
            let view = cx.new(|cx| AccountDialog::new(services, waiting, this, window, cx));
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
    fn read(imports: &notion_client::Imports) -> Option<Self> {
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
    /// Notion is asked for something, or the answers are read.
    Busy {
        what: &'static str,
        progress: Arc<Progress>,
        is_download: bool,
        is_key_kept: bool,
        _tick: Task<()>,
    },
}

struct AccountDialog {
    services: NotionServices,
    workspace: WeakEntity<Workspace>,
    key: Entity<PasswordField>,
    stage: Stage,
    focus: FocusHandle,
    _key_events: Subscription,
}

impl AccountDialog {
    fn new(
        services: NotionServices,
        waiting: Option<Waiting>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = cx.new(|cx| PasswordField::new("Key", window, cx).placeholder("ntn_…"));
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
        what: &'static str,
        is_download: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Arc<Progress> {
        let progress = Arc::new(Progress::default());
        self.stage = Stage::Busy {
            what,
            progress: progress.clone(),
            is_download,
            is_key_kept: true,
            _tick: tick(cx),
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
            return self.ask_for_key(purpose, Some("Paste the key".to_owned()), window, cx);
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
        let progress = self.be_busy("Looking for your pages…", false, window, cx);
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
                    this.ask_for_key(Purpose::Begin, Some(NOTHING_SHARED.to_owned()), window, cx);
                }
                Ok((account, items)) => {
                    let name = account.name.unwrap_or_else(|| UNNAMED.to_owned());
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
        let mut purpose = match choice {
            Some(_) => Purpose::Begin,
            None => Purpose::Resume,
        };
        let progress = self.be_busy("Downloading from Notion", true, window, cx);
        let imports = self.services.imports.clone();
        let workspace = self.workspace.clone();
        let stop = progress.clone();
        cx.spawn_in(window, async move |this, cx| {
            let begun = cx.background_spawn({
                let (client, progress) = (client.clone(), progress.clone());
                async move {
                    let download = match choice {
                        Some(choice) => imports.begin(&client, choice, &progress)?,
                        None => imports.resume(&client, &progress)?,
                    };
                    let name = imports.unfinished()?.and_then(|import| import.workspace);
                    Ok((download, name.unwrap_or_else(|| UNNAMED.to_owned())))
                }
            });
            let account = match begun.await {
                Ok((download, name)) => {
                    // From here on there is something to go on with.
                    purpose = Purpose::Resume;
                    let is_kept = download.is_key_kept;
                    this.update(cx, |this, cx| this.say_key_kept(is_kept, cx))
                        .ok();
                    let read =
                        cx.background_spawn(
                            async move { read_account(download, &client, &progress) },
                        );
                    read.await.map(|account| Origin::Account {
                        account: Box::new(account),
                        name,
                    })
                }
                Err(error) => Err(error),
            };
            match account.and_then(|origin| stop.check().map(|()| origin)) {
                Ok(origin) => finish(origin, &this, &workspace, cx),
                Err(error) => {
                    this.update_in(cx, |this, window, cx| {
                        this.fail(&error, purpose, window, cx)
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    fn say_key_kept(&mut self, is_kept: bool, cx: &mut Context<Self>) {
        if let Stage::Busy { is_key_kept, .. } = &mut self.stage {
            *is_key_kept = is_kept;
            cx.notify();
        }
    }

    /// Changes what is not finished, and shows the first question again.
    fn change_waiting(
        &mut self,
        change: fn(&notion_client::Imports) -> notion_client::Result<()>,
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
        label: &'static str,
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
        Self::button("notion.cancel", "Cancel", ButtonVariant::Ghost, close, cx)
    }

    fn start_part(&self, way: Way, cx: &Context<Self>) -> Div {
        let card = |id: &'static str, title: &'static str, description: &'static str, own: Way| {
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
                "An export file",
                "A zip that Notion makes, best as HTML. Needs no key, and is the quickest way for a \
                 large workspace.",
                Way::Archive,
            ))
            .child(card(
                "notion.account",
                "Your Notion account",
                "Also brings the views of databases with their filters and sorting, exact dates, and \
                 the text of formulas. Needs a key that you create in Notion.",
                Way::Account,
            ))
            .child(
                buttons()
                    .child(Self::cancel_button(cx))
                    .child(Self::button(
                        "notion.next",
                        "Continue",
                        ButtonVariant::Default,
                        go_on,
                        cx,
                    )),
            )
    }

    fn waiting_part(&self, waiting: &Waiting, cx: &Context<Self>) -> Div {
        let discard = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.change_waiting(notion_client::Imports::discard, window, cx);
        };
        let discard = Self::button(
            "notion.discard",
            "Discard",
            ButtonVariant::Ghost,
            discard,
            cx,
        );
        let (import, has_key) = match waiting {
            Waiting::Known { import, has_key } => (import, *has_key),
            Waiting::Unreadable(error) => {
                return column()
                    .child(heading("An import that cannot continue".to_owned()))
                    .child(muted(error.clone(), cx))
                    .child(buttons().child(discard));
            }
        };
        let name = import.workspace.as_deref().unwrap_or(UNNAMED);
        let began = import.began.to_zoned(TimeZone::system());
        let text = format!(
            "It began on {}. What came so far is on this computer, outside of your vault. It goes \
             away after a week without use, and the key with it.",
            began.strftime("%B %-d at %H:%M")
        );
        let forget = has_key.then(|| {
            let forget = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.change_waiting(notion_client::Imports::forget_key, window, cx);
            };
            Self::button(
                "notion.forget-key",
                "Forget Key",
                ButtonVariant::Ghost,
                forget,
                cx,
            )
        });
        let archive = Self::button(
            "notion.use-archive",
            "Use an Export File…",
            ButtonVariant::Ghost,
            Self::use_archive,
            cx,
        );
        let resume = Self::button(
            "notion.resume",
            "Continue",
            ButtonVariant::Default,
            Self::resume,
            cx,
        );
        column()
            .child(heading(format!("The import of {name} is not finished")))
            .child(muted(text, cx))
            .child(
                div()
                    .flex()
                    .child(archive)
                    .child(div().flex_1())
                    .child(buttons().children(forget).child(discard).child(resume)),
            )
    }

    fn key_part(&self, purpose: Purpose, problem: Option<&str>, cx: &Context<Self>) -> Div {
        const STEPS: [&str; 4] = [
            "Open your connections in Notion and create one with the method API token.",
            "In its Configuration tab, leave only Read content on, and user information without \
             email addresses.",
            "In its Content access tab, choose Edit access and mark the pages to import. Those \
             inside of them come too.",
            "Copy the token from the Configuration tab and paste it here.",
        ];
        let about = match purpose {
            Purpose::Begin => {
                "Pitaya asks Notion for your pages with a key. It only reads, and only what you share \
                 with it:"
            }
            Purpose::Resume => "To go on, paste the key of the same connection again.",
        };
        let other = "Only an owner of the workspace can create a connection. A personal access token \
                     works too, but it reaches everything that you can see.";
        let kept = "The key stays in the keychain of this computer until the import ends, and goes \
                    only to Notion.";
        let is_new = purpose == Purpose::Begin;
        let help = column()
            .child(muted(about.to_owned(), cx))
            .children(is_new.then(|| steps(&STEPS)))
            .children(is_new.then(|| {
                let button = connections_button("Open Connections in Notion");
                div().flex().child(button)
            }))
            .children(is_new.then(|| muted(other.to_owned(), cx)));
        column()
            .min_h_0()
            .child(div().id("help").min_h_0().overflow_y_scroll().child(help))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(6.))
                    .child(Label::new("Key"))
                    .child(
                        div()
                            .debug_selector(|| "notion.key".to_owned())
                            .child(self.key.clone()),
                    ),
            )
            .child(muted(kept.to_owned(), cx))
            .children(problem.map(|problem| problem_line(problem, cx)))
            .child(buttons().child(Self::cancel_button(cx)).child(Self::button(
                "notion.use-key",
                "Continue",
                ButtonVariant::Default,
                Self::take_key,
                cx,
            )))
    }

    fn pages_part(&self, workspace: &str, tree: &Entity<PageTree>, cx: &Context<Self>) -> Div {
        let start = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let Stage::Pages { client, tree, .. } = &this.stage else {
                return;
            };
            if let Some(choice) = tree.read(cx).choice() {
                let client = client.clone();
                this.download(client, Some(choice), window, cx);
            }
        };
        let links = "A link to a page that you leave out will still lead to Notion.";
        column()
            .child(heading(workspace.to_owned()))
            .child(tree.clone())
            .child(muted(format!("{} {links}", tree.read(cx).summary()), cx))
            .child(buttons().child(Self::cancel_button(cx)).child(Self::button(
                "notion.download",
                "Download",
                ButtonVariant::Default,
                start,
                cx,
            )))
    }

    fn busy_part(
        what: &'static str,
        progress: &Arc<Progress>,
        is_download: bool,
        is_key_kept: bool,
        cx: &Context<Self>,
    ) -> Div {
        let (pages, known) = (progress.pages(), progress.known());
        let share = pages as f32 / known.max(1) as f32;
        let mut text = what.to_owned();
        if known > 0 {
            text = format!("{pages} of {known} pages and databases found so far");
            if progress.files() > 0 {
                text.push_str(&format!(", {}", count(progress.files(), "file")));
            }
        }
        let later = is_download.then(|| {
            let mut later = "You can stop or close this, and go on later with Import from Notion. \
                             Your vault does not change until everything is here."
                .to_owned();
            if !is_key_kept {
                later.push_str(" Your keychain did not take the key, so you will be asked for it.");
            }
            muted(later, cx)
        });
        let stopped = progress.clone();
        let stop = Button::new("stop", "Stop").on_click(move |_, _, _| stopped.stop());
        column()
            .debug_selector(|| "notion.busy".to_owned())
            .children(later)
            .child(busy(what, share, text, stop))
    }
}

fn column() -> Div {
    div().flex().flex_col().gap(rems_from_px(14.))
}

fn read_account(
    download: Download,
    client: &Client,
    progress: &Progress,
) -> notion_client::Result<Account> {
    let summary = download.run(client, progress)?;
    Account::read(download, &summary, TimeZone::system())
}

/// Goes on as with an archive, unless the person closed the dialog.
fn finish(
    origin: Origin,
    this: &WeakEntity<AccountDialog>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) {
    let closed = this.update(cx, |_, cx| cx.emit(DismissEvent));
    if closed.is_ok() {
        workspace
            .update_in(cx, |workspace, window, cx| {
                show(Ok(origin), workspace, window, cx);
            })
            .ok();
    }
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
            } => self.pages_part(workspace, tree, cx).into_any_element(),
            Stage::Busy {
                what,
                progress,
                is_download,
                is_key_kept,
                ..
            } => Self::busy_part(what, progress, *is_download, *is_key_kept, cx).into_any_element(),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(TITLE, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
