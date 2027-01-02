//! The dialog that makes a new vault, on this computer alone or also in an account.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    Styled, Subscription, Task, Window, div,
};
use language::tr;
use onboarding::{CreateError, create_folder, pieces::location, place, usual_place};
use settings_ui::open_dialog;
use sync::{
    TeamId,
    wire::{EncryptionMode, Team},
};
use sync_client::{Client, Error};
use sync_engine::link::{self, LinkError, Server};
use ui::{PopUpButton, TextField, TextFieldEvent};
use vault::Vault;
use workspace::{AppStore, open_vault};

use crate::{
    SyncAccount, SyncServices,
    account_vaults::folders_here,
    dialog::{self, press, quiet_button},
    form::{button, labelled},
    sentence,
    services::server_at,
    unlock::open_keys,
    vault_choice::{free_name, protection},
};

/// Gives a folder to the account as a new vault. After a try that stopped half way it goes on.
pub(crate) fn put_in_account(
    folder: &Path,
    client: &Client,
    server: &Server,
    mode: EncryptionMode,
    team: Option<&TeamId>,
) -> Result<(), LinkError> {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    let name = name.to_string_lossy().into_owned();
    let vaults = client.vaults()?;
    let name = free_name(&name, vaults.iter()).unwrap_or(name);
    let (vault, _events) = Vault::open(folder)?;
    link::create(&vault, client, server, &name, mode, team).map(drop)
}

/// The end of a try that failed: the folder stays a vault of this computer alone.
pub(crate) fn keep_out_of_account(folder: &Path) -> Result<(), LinkError> {
    let (vault, _events) = Vault::open(folder)?;
    link::unlink(&vault)
}

/// Shows the dialog in the settings window, for a vault of a team that the person manages.
pub fn new_vault_in(team: Team, account: Entity<SyncAccount>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| {
        let mut dialog = NewVault::new(window, cx);
        dialog.choose_team(team, account, cx);
        dialog
    });
    open_dialog(tr!("New Vault"), dialog, window, cx);
}

/// An account that can get the vault, with the teams that the person manages there.
struct Candidate {
    account: Entity<SyncAccount>,
    teams: Vec<Team>,
    reading: Option<Task<()>>,
}

/// What gets the vault: the person's own account, or a team of it.
#[derive(Clone, PartialEq, Eq)]
struct Place {
    account: Entity<SyncAccount>,
    team: Option<TeamId>,
}

/// Where a vault goes, decided once for a whole try.
struct Target {
    account: Entity<SyncAccount>,
    team: Option<TeamId>,
}

pub(crate) struct NewVault {
    name: Entity<TextField>,
    /// The folder that the vault goes into.
    parent: PathBuf,
    accounts: Vec<Candidate>,
    /// What the person chose and its name, or `None` in it for this computer alone.
    place: Option<Option<(Place, String)>>,
    mode: EncryptionMode,
    /// The folder, once it is there. An account that did not get it can be asked again.
    made: Option<PathBuf>,
    has_failed: bool,
    needs_plan: bool,
    is_busy: bool,
    problem: Option<SharedString>,
    task: Task<()>,
    choosing: Task<()>,
    _looking: Task<()>,
    _changes: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for NewVault {}

impl Focusable for NewVault {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl NewVault {
    pub fn open(window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| Self::new(window, cx));
        open_dialog(tr!("New Vault"), dialog, window, cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name =
            cx.new(|cx| TextField::new(tr!("Vault Name"), window, cx).placeholder(tr!("Recipes")));
        let typing = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Submitted => this.create(window, cx),
            TextFieldEvent::Changed => {
                this.problem = None;
                cx.notify();
            }
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        let here = folders_here(cx);
        let looking = cx.spawn(async move |this, cx| {
            let here = here.await;
            this.update(cx, |this, cx| {
                for (server, _) in here.keys() {
                    this.add(SyncAccount::on(server, cx), cx);
                }
            })
            .ok();
        });
        let mut this = Self {
            name,
            parent: usual_place(cx),
            accounts: Vec::new(),
            place: None,
            mode: EncryptionMode::Managed,
            made: None,
            has_failed: false,
            needs_plan: false,
            is_busy: false,
            problem: None,
            task: Task::ready(()),
            choosing: Task::ready(()),
            _looking: looking,
            _changes: vec![typing],
        };
        for account in SyncAccount::in_use(cx) {
            this.add(account, cx);
        }
        if let Some(official) = cx.global::<SyncServices>().official.clone() {
            this.add(SyncAccount::on(&official, cx), cx);
        }
        this
    }

    fn add(&mut self, account: Entity<SyncAccount>, cx: &mut Context<Self>) {
        if self.accounts.iter().any(|known| known.account == account) {
            return;
        }
        self._changes
            .push(cx.observe(&account, |this, account, cx| {
                let server = account.read(cx).server().clone();
                for account in SyncAccount::all_on(&server, cx) {
                    this.add(account, cx);
                }
                this.read_teams(cx);
                cx.notify();
            }));
        account.update(cx, SyncAccount::load);
        self.accounts.push(Candidate {
            account,
            teams: Vec::new(),
            reading: None,
        });
        self.read_teams(cx);
        cx.notify();
    }

    fn choose_team(&mut self, team: Team, account: Entity<SyncAccount>, cx: &mut Context<Self>) {
        let place = Place {
            account: account.clone(),
            team: Some(team.id.clone()),
        };
        self.place = Some(Some((place, team.name.clone())));
        self.add(account.clone(), cx);
        let mut accounts = self.accounts.iter_mut();
        if let Some(known) = accounts.find(|known| known.account == account) {
            known.teams = vec![team];
        }
    }

    fn read_teams(&mut self, cx: &mut Context<Self>) {
        for known in &mut self.accounts {
            let account = known.account.read(cx);
            if known.reading.is_some() || account.signed_in().is_none() {
                continue;
            }
            let client = account.client().clone();
            let teams = cx.background_spawn(async move {
                match client.capabilities()?.teams {
                    true => client.teams().map(|teams| teams.items),
                    false => Ok(Vec::new()),
                }
            });
            let account = known.account.clone();
            known.reading = Some(cx.spawn(async move |this, cx| {
                let teams = match teams.await {
                    Ok(teams) => teams,
                    Err(error) => {
                        log::warn!("the teams that can get a new vault are not known: {error}");
                        return;
                    }
                };
                this.update(cx, |this, cx| {
                    let mut accounts = this.accounts.iter_mut();
                    if let Some(known) = accounts.find(|known| known.account == account) {
                        known.teams = teams;
                        known.teams.retain(|team| team.role.is_manager());
                    }
                    cx.notify();
                })
                .ok();
            }));
        }
    }

    /// What can get the vault, each with its name.
    fn places(&self, cx: &App) -> Vec<(Place, String)> {
        let accounts = self.accounts.iter().filter_map(|known| {
            let account = known.account.read(cx);
            let email = account.signed_in()?.email.clone();
            Some((&known.account, email, &known.teams))
        });
        let accounts: Vec<_> = accounts.collect();
        let server = |account: &Entity<SyncAccount>| account.read(cx).server().clone();
        let mut servers = accounts.iter().map(|(account, ..)| server(account));
        let first = servers.next();
        let has_servers = servers.any(|server| Some(server) != first);
        let has_many = accounts.len() > 1;
        let places = accounts.into_iter().flat_map(|(account, email, teams)| {
            let server = server(account);
            let teams = teams.iter();
            let teams = teams.map(|team| {
                let name = match has_many {
                    true => format!("{} · {email}", team.name),
                    false => team.name.clone(),
                };
                (Some(team.id.clone()), name)
            });
            let teams: Vec<_> = teams.collect();
            [(None, email)]
                .into_iter()
                .chain(teams)
                .map(move |(team, name)| {
                    let name = match has_servers {
                        true => tr!("{name} on {server}"),
                        false => name,
                    };
                    let account = account.clone();
                    (Place { account, team }, name)
                })
        });
        places.collect()
    }

    /// What gets the vault, or nothing for this computer alone. Without an answer of the person it
    /// is the first account. A chosen one can be gone.
    fn place(&self, cx: &App) -> Option<(Place, String)> {
        match &self.place {
            None => self.places(cx).into_iter().next(),
            Some(chosen) => chosen.clone(),
        }
    }

    /// The account behind a place, unless the place is gone.
    fn target(&self, place: Place, cx: &App) -> Option<Target> {
        if !self.places(cx).iter().any(|(known, _)| *known == place) {
            return None;
        }
        Some(Target {
            account: place.account,
            team: place.team,
        })
    }

    fn choose_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("Choose").into()),
        });
        self.choosing = cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| {
                match chosen {
                    Ok(Ok(Some(folders))) => {
                        this.problem = None;
                        this.parent = folders.into_iter().next().unwrap_or(this.parent.clone());
                    }
                    Ok(Err(error)) => this.problem = Some(error.to_string().into()),
                    Ok(Ok(None)) | Err(_) => {}
                }
                window.focus(&this.name.focus_handle(cx), cx);
                cx.notify();
            })
            .ok();
        });
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let folder = match &self.made {
            Some(folder) => Ok(folder.clone()),
            None => place(&self.parent, &self.name.read(cx).text(cx)),
        };
        let folder = match folder {
            Ok(folder) => folder,
            Err(problem) => return self.fail(&problem, cx),
        };
        let place = self.place(cx);
        // Another try goes to the same place.
        self.place = Some(place.clone());
        let Some((place, name)) = place else {
            return self.make(folder, None, cx);
        };
        let Some(target) = self.target(place, cx) else {
            let problem = tr!("“{name}” is not available any more, so it cannot get the vault");
            return self.fail(&problem, cx);
        };
        if self.mode != EncryptionMode::EndToEnd {
            return self.make(folder, Some(target), cx);
        }
        let keys = open_keys(&target.account, window, cx);
        self.task = cx.spawn(async move |this, cx| {
            if keys.await {
                this.update(cx, |this, cx| this.make(folder, Some(target), cx))
                    .ok();
            }
        });
    }

    fn make(&mut self, folder: PathBuf, target: Option<Target>, cx: &mut Context<Self>) {
        self.problem = None;
        self.needs_plan = false;
        self.is_busy = true;
        cx.notify();
        let is_made = self.made.is_some();
        let place = folder.clone();
        let created: Task<Result<(), CreateError>> = cx.background_spawn(async move {
            match is_made {
                true => Ok(()),
                false => create_folder(&place),
            }
        });
        self.task = cx.spawn(async move |this, cx| {
            let created = created.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match (created, target) {
                    (Err(problem), _) => this.fail(&problem, cx),
                    (Ok(()), None) => this.finish(folder, cx),
                    (Ok(()), Some(target)) => this.connect(folder, target, cx),
                }
            })
            .ok();
        });
    }

    fn connect(&mut self, folder: PathBuf, target: Target, cx: &mut Context<Self>) {
        AppStore::remember_vault(&folder, None, &folder, cx);
        self.made = Some(folder.clone());
        let client = target.account.read(cx).client().clone();
        let server = server_at(client.server(), cx);
        let mode = self.mode;
        let place = folder.clone();
        let connected = cx.background_spawn(async move {
            put_in_account(&place, &client, &server, mode, target.team.as_ref())
        });
        self.wait_for(connected, folder, cx);
    }

    fn keep_here(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.made.clone() else {
            return;
        };
        let place = folder.clone();
        let kept = cx.background_spawn(async move { keep_out_of_account(&place) });
        self.wait_for(kept, folder, cx);
    }

    fn wait_for(
        &mut self,
        work: Task<Result<(), LinkError>>,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        self.is_busy = true;
        cx.notify();
        self.task = cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match done {
                    Ok(()) => this.finish(folder, cx),
                    Err(problem) => {
                        this.has_failed = true;
                        this.needs_plan = this.is_official(cx)
                            && matches!(
                                problem,
                                LinkError::Server(Error::PlanLimit(_) | Error::TooManyVaults)
                            );
                        this.fail(&problem, cx);
                    }
                }
            })
            .ok();
        });
    }

    /// Whether the vault goes to the server that has the plans.
    fn is_official(&self, cx: &App) -> bool {
        let place = self.place(cx);
        place.is_some_and(|(place, _)| {
            let account = place.account.read(cx);
            server_at(account.server(), cx) == Server::Official
        })
    }

    fn fail(&mut self, problem: &impl std::fmt::Display, cx: &mut Context<Self>) {
        self.problem = Some(sentence(problem));
        cx.notify();
    }

    fn finish(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
        cx.defer(|cx| open_vault(folder, None, cx));
    }

    /// Asks where the vault can live, once there is an account.
    fn place_choice(&self, cx: &Context<Self>) -> Option<Div> {
        let chosen = self.place(cx);
        let mut places = self.places(cx);
        if let Some(gone) = &chosen
            && places.iter().all(|(place, _)| *place != gone.0)
        {
            places.push(gone.clone());
        }
        if places.is_empty() {
            return None;
        }
        let chosen = chosen.and_then(|(chosen, _)| {
            let mut places = places.iter();
            places.position(|(place, _)| *place == chosen)
        });
        let names = places.iter().map(|(_, name)| name.clone());
        let names: Vec<_> = [tr!("Only on this computer").to_string()]
            .into_iter()
            .chain(names)
            .collect();
        let this = cx.weak_entity();
        let select = PopUpButton::new(
            "vault.account",
            tr!("Sync with"),
            names,
            chosen.map_or(0, |place| place + 1),
        )
        .disabled(self.is_busy)
        .on_select(move |index, _, cx| {
            let place = index.checked_sub(1).and_then(|index| places.get(index));
            let place = place.cloned();
            this.update(cx, |this, cx| {
                this.place = Some(place);
                this.problem = None;
                cx.notify();
            })
            .ok();
        });
        let select = div()
            .debug_selector(|| "vault.account".to_owned())
            .child(select);
        let select = div().flex().child(select);
        Some(labelled("vault.place", tr!("Sync With"), select))
    }
}

impl Render for NewVault {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dialog = dialog::body(dialog::WIDTH).child(dialog::header(tr!("New Vault"), cx));
        let problem = self.problem.clone().map(|text| dialog::problem(text, cx));
        if let Some(folder) = self.made.as_ref().filter(|_| self.has_failed) {
            let plans = cx.global::<SyncServices>().plans.clone();
            let plans = plans.filter(|_| self.needs_plan).map(|page| {
                quiet_button("vault.plans", tr!("See Plans"), false, move |_, cx| {
                    cx.open_url(&page);
                })
            });
            let keep = press(cx, |this, _, cx| this.keep_here(cx));
            let keep = quiet_button(
                "vault.keep-here",
                tr!("Use without Sync"),
                self.is_busy,
                keep,
            );
            let again = button(
                "vault.create",
                tr!("Try Again"),
                true,
                self.is_busy,
                press(cx, Self::create),
            );
            let what = tr!(
                "The folder {folder} is ready, but the vault is not on the server yet.",
                folder = folder.display()
            );
            return dialog
                .child(dialog::note(what, cx))
                .children(problem)
                .child(dialog::footer(plans, [keep, again]));
        }
        let place = self.place(cx);
        let choose = |mode| {
            press(cx, move |this: &mut Self, _, cx| {
                this.mode = mode;
                cx.notify();
            })
        };
        let protection = place.map(|_| {
            labelled(
                "vault.protection",
                tr!("Protection"),
                protection(self.mode, choose, cx),
            )
        });
        let place = location(&self.parent, press(cx, Self::choose_parent), cx);
        let cancel = press(cx, |_, _, cx| cx.emit(DismissEvent));
        let label = if self.is_busy {
            tr!("Creating")
        } else {
            tr!("Create Vault")
        };
        dialog
            .child(labelled("vault.name", tr!("Name"), self.name.clone()))
            .child(labelled("vault.folder", tr!("Folder"), place))
            .children(self.place_choice(cx))
            .children(protection)
            .children(problem)
            .child(dialog::buttons([
                quiet_button("vault.cancel", tr!("Cancel"), self.is_busy, cancel),
                button(
                    "vault.create",
                    label,
                    true,
                    self.is_busy,
                    press(cx, Self::create),
                ),
            ]))
    }
}
