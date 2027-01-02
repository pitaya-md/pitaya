//! Gives a vault another protection. A vault keeps the one that it was made with, so this makes a new
//! vault on the server and sends the files of this computer there.

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, WeakEntity, Window, div,
};
use language::{Text, tr};
use onboarding::pieces::caution;
use settings_ui::open_dialog;
use sync::{
    SyncPreferences, SyncRules, VaultId,
    wire::{EncryptionMode, VaultOverview},
};
use sync_client::{Error, VaultFiles};
use sync_engine::link;
use ui::{Icon, IconName, Spinner, TextField, TextFieldEvent, ThemeContext, Tone, rems_from_px};
use vault::{Entry, Vault, VaultPath};

use crate::{
    VaultSync,
    dialog::{self, press, quiet_button},
    form::{button, labelled, space},
    sentence,
    unlock::open_keys,
    vault_choice::{Room, free_name},
};

const NAMES: usize = 3;
const CHANGED: Text = tr!("The vault changed. Look at what stays behind again.");
const NOT_SYNCED: Text = tr!(
    "This vault is not in sync now. Wait until it is, and decide what needs a decision, so that \
     nothing is left out."
);

pub(crate) fn mode_name(mode: EncryptionMode) -> Text {
    match mode {
        EncryptionMode::Managed => tr!("Standard"),
        EncryptionMode::EndToEnd => tr!("Private"),
    }
}

fn other(mode: EncryptionMode) -> EncryptionMode {
    match mode {
        EncryptionMode::Managed => EncryptionMode::EndToEnd,
        EncryptionMode::EndToEnd => EncryptionMode::Managed,
    }
}

/// What the person has to know before.
struct Known {
    room: Option<Room>,
    /// What the vault has and this folder does not send.
    behind: Vec<String>,
    free_name: Option<String>,
}

impl Known {
    fn read(
        files: &VaultFiles,
        vault: &Vault,
        preferences: &SyncPreferences,
        name: &str,
    ) -> Result<Self, Error> {
        let client = files.client();
        Ok(Self {
            behind: left_behind(files, vault, preferences)?,
            free_name: free_name(name, client.vaults()?.iter()),
            room: Room::read(client, vault, preferences),
        })
    }

    fn obstacle(&self) -> Option<String> {
        let room = self.room?;
        if let Some(words) = room.lacks_vaults() {
            return Some(words);
        }
        let left = room.left().filter(|_| room.lacks_space())?;
        Some(tr!(
            "The account has {left} left, and a second copy of this vault takes {space}.",
            left = space(left),
            space = space(room.folder)
        ))
    }
}

fn left_behind(
    files: &VaultFiles,
    vault: &Vault,
    preferences: &SyncPreferences,
) -> Result<Vec<String>, Error> {
    let rules = SyncRules::new(preferences.clone());
    let snapshot = vault.snapshot();
    let is_here = |path: &str| {
        let Ok(place) = VaultPath::parse(path) else {
            return false;
        };
        let is_file = |entry: &Entry| !entry.is_folder();
        !rules.ignores_file(path)
            && (snapshot.entry(&place).is_some_and(is_file) || vault.location_of(&place).is_file())
    };
    let listed = files.list()?.files;
    let known = listed.items.iter().map(|file| file.path.as_str());
    let unknown = listed.rejected.iter().map(|file| file.key.as_str());
    let mut behind: Vec<_> = known
        .filter(|path| !is_here(path))
        .chain(unknown)
        .map(str::to_owned)
        .collect();
    behind.sort();
    Ok(behind)
}

pub(crate) struct ProtectionDialog {
    sync: WeakEntity<VaultSync>,
    from: VaultId,
    /// The same for another try, so that it does not make another vault.
    id: VaultId,
    mode: EncryptionMode,
    old_name: SharedString,
    people: usize,
    invites: usize,
    has_rules: bool,
    name: Entity<TextField>,
    known: Option<Known>,
    is_busy: bool,
    problem: Option<SharedString>,
    task: Task<()>,
    _submits: Subscription,
}

impl EventEmitter<DismissEvent> for ProtectionDialog {}

impl Focusable for ProtectionDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl ProtectionDialog {
    pub fn open(sync: &Entity<VaultSync>, window: &mut Window, cx: &mut App) {
        let state = sync.read(cx);
        let Some(overview) = state.overview().filter(|_| state.can_change_protection()) else {
            return;
        };
        let VaultOverview {
            vault_id,
            members,
            rules,
            invites,
            settings,
            encryption_mode: Some(mode),
            ..
        } = overview
        else {
            return;
        };
        let (from, mode) = (vault_id.clone(), other(*mode));
        let people = members.items.len().saturating_sub(1);
        let (invites, has_rules) = (invites.items.len(), !rules.items.is_empty());
        let old_name: SharedString = match settings.name.trim() {
            "" => state.vault_name().into(),
            name => name.to_owned().into(),
        };
        let sync = sync.downgrade();
        let title = tr!("Change to {mode}", mode = mode_name(mode));
        let dialog = cx.new(|cx| {
            let name = cx.new(|cx| TextField::new(tr!("Vault Name"), window, cx));
            name.update(cx, |field, cx| field.set_text(&old_name, cx));
            let submits = cx.subscribe_in(
                &name,
                window,
                |this: &mut Self, _, event, window, cx| match event {
                    TextFieldEvent::Submitted => this.create(window, cx),
                    TextFieldEvent::Changed => cx.notify(),
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                },
            );
            let mut this = Self {
                sync,
                from,
                id: link::new_id(),
                mode,
                old_name,
                people,
                invites,
                has_rules,
                name,
                known: None,
                is_busy: false,
                problem: None,
                task: Task::ready(()),
                _submits: submits,
            };
            this.look(cx);
            this
        });
        open_dialog(title, dialog, window, cx);
    }

    fn read(&self, cx: &App) -> Task<Result<Known, SharedString>> {
        let not_synced = || Task::ready(Err(NOT_SYNCED.into()));
        let Some(sync) = self.sync.upgrade() else {
            return not_synced();
        };
        let sync = sync.read(cx);
        let open = sync.open_vault().filter(|_| sync.is_settled());
        let parts = open.zip(sync.files()).zip(sync.link());
        let Some(((open, files), link)) = parts else {
            return not_synced();
        };
        let vault = open.read(cx).vault().clone();
        let preferences = link.preferences.clone();
        let name = self.old_name.clone();
        cx.background_spawn(async move {
            Known::read(&files, &vault, &preferences, &name).map_err(|error| sentence(&error))
        })
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        let known = self.read(cx);
        self.task = cx.spawn(async move |this, cx| {
            let known = known.await;
            this.update(cx, |this, cx| {
                match known {
                    Ok(known) => {
                        if let Some(name) = &known.free_name
                            && this.name.read(cx).text(cx) == *this.old_name
                        {
                            this.name.update(cx, |field, cx| field.set_text(name, cx));
                        }
                        this.known = Some(known);
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn new_name(&self, cx: &App) -> Option<String> {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        (!name.is_empty()).then_some(name)
    }

    fn is_ready(&self, cx: &App) -> bool {
        let is_free = |known: &Known| known.obstacle().is_none();
        !self.is_busy && self.known.as_ref().is_some_and(is_free) && self.new_name(cx).is_some()
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.sync.upgrade();
        let account = account.and_then(|sync| sync.read(cx).account().cloned());
        let Some((account, name)) = account.zip(self.new_name(cx)).filter(|_| self.is_ready(cx))
        else {
            return;
        };
        let keys = match self.mode {
            EncryptionMode::EndToEnd => open_keys(&account, window, cx),
            EncryptionMode::Managed => Task::ready(true),
        };
        self.is_busy = true;
        self.problem = None;
        self.task = cx.spawn(async move |this, cx| {
            let outcome = match keys.await {
                true => Self::replace(&this, name, cx).await,
                false => Ok(false),
            };
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match outcome {
                    Ok(true) => cx.emit(DismissEvent),
                    Ok(false) => {}
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    /// Looks once more, because other computers go on while the person reads.
    async fn replace(
        this: &WeakEntity<Self>,
        name: String,
        cx: &mut gpui::AsyncApp,
    ) -> Result<bool, SharedString> {
        let gone = |_| SharedString::from(NOT_SYNCED);
        let known = this.update(cx, |this, cx| this.read(cx)).map_err(gone)?;
        let known = known.await?;
        let replaced = this
            .update(cx, |this, cx| {
                let shown = this.known.as_ref().map(|known| &known.behind);
                if shown != Some(&known.behind) || known.obstacle().is_some() {
                    this.known = Some(known);
                    return Err(SharedString::from(CHANGED));
                }
                let sync = this.sync.upgrade().ok_or(NOT_SYNCED)?;
                Ok(sync.update(cx, |sync, cx| {
                    let (from, id) = (this.from.clone(), this.id.clone());
                    sync.replace_vault(from, id, name, this.mode, this.old_name.clone(), cx)
                }))
            })
            .map_err(gone)??;
        replaced.await.map(|()| true)
    }

    /// What happens, one thing on each line.
    fn points(&self) -> Vec<(IconName, String)> {
        let old = &self.old_name;
        let readers = match self.mode {
            EncryptionMode::EndToEnd => {
                tr!(
                    "Only you and the people you invite can open the new vault. Without the \
                     password and the recovery key, nobody can."
                )
            }
            EncryptionMode::Managed => {
                tr!(
                    "Whoever runs the server can read the new vault. A forgotten password does \
                     not cost you the vault."
                )
            }
        };
        let mut points = vec![
            (IconName::Lock, readers.to_string()),
            (
                IconName::Laptop,
                tr!("Files and comments on this computer stay as they are.").to_string(),
            ),
            (
                IconName::History,
                tr!("Earlier versions, deleted notes and public links stay in “{old}”."),
            ),
        ];
        let people = match self.people {
            0 => None,
            1 => Some(tr!("1 other person stays there too.").to_string()),
            people => Some(tr!("{people} other people stay there too.")),
        };
        let has_people = people.is_some() || self.invites > 0;
        let again = has_people.then(|| tr!("Invite people again.").to_string());
        let rules = self
            .has_rules
            .then(|| tr!("First restrict folders and notes again.").to_string());
        let shared: Vec<_> = [people, rules, again].into_iter().flatten().collect();
        if !shared.is_empty() {
            points.push((IconName::Users, shared.join(" ")));
        }
        points.push((
            IconName::Monitor,
            tr!("Your other computers use “{old}” until you connect them to the new vault."),
        ));
        let space = match self.mode {
            EncryptionMode::EndToEnd => {
                tr!(
                    "“{old}” takes space, and the server can read it, until you delete it in \
                     Settings, Vaults."
                )
            }
            EncryptionMode::Managed => {
                tr!("“{old}” takes space until you delete it in Settings, Vaults.")
            }
        };
        points.push((IconName::Server, space));
        points
    }

    fn behind(&self) -> Option<String> {
        let behind = &self.known.as_ref()?.behind;
        let names: Vec<_> = behind.iter().take(NAMES).map(String::as_str).collect();
        let (count, more) = (behind.len(), behind.len().saturating_sub(NAMES));
        let names = match more {
            0 => names.join(", "),
            _ => tr!("{names} and {more} more", names = names.join(", ")),
        };
        (count > 0).then(|| {
            tr!(
                count,
                one: "{count} file does not go along, because it is excluded or not on this \
                      computer: {names}.",
                other: "{count} files do not go along, because they are excluded or not on this \
                        computer: {names}.",
            )
        })
    }
}

fn point((icon, text): (IconName, String), cx: &App) -> Div {
    let color = Tone::Secondary.color(cx.theme());
    let icon = Icon::new(icon).color(color);
    div()
        .flex()
        .gap(rems_from_px(10.))
        .child(div().flex_none().pt(rems_from_px(1.)).child(icon))
        .child(dialog::note(text, cx).flex_1().min_w_0())
}

impl Render for ProtectionDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = tr!("Change to {mode}?", mode = mode_name(self.mode));
        let intro = tr!(
            "A vault keeps the protection it was made with, so Pitaya makes a new one and sends \
             the files of this computer there."
        );
        let points = self.points().into_iter().map(|line| point(line, cx));
        let points = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .children(points);
        let warning = |id: &'static str, words: String| {
            let words = caution(words, cx).mt_0().max_w_full();
            words.debug_selector(move || id.to_owned())
        };
        let behind = self
            .behind()
            .map(|words| warning("sync.stays-behind", words));
        let obstacle = self.known.as_ref().and_then(Known::obstacle);
        let obstacle = obstacle.map(|words| warning("sync.no-room", words));
        let waits = (self.known.is_none() && self.problem.is_none())
            .then(|| Spinner::new("sync.protection-wait", tr!("Asking the server")));
        let cancel = press(cx, |_, _, cx| cx.emit(DismissEvent));
        let cancel = quiet_button(
            "sync.protection-cancel",
            tr!("Cancel"),
            self.is_busy,
            cancel,
        );
        let go_on = match self.known.is_none() && self.problem.is_some() {
            true => {
                let again = press(cx, |this, _, cx| this.look(cx));
                button(
                    "sync.protection-again",
                    tr!("Try Again"),
                    true,
                    false,
                    again,
                )
            }
            false => {
                let label = match self.is_busy {
                    true => tr!("Creating"),
                    false => tr!("Create and Send"),
                };
                let create = press(cx, Self::create);
                button("sync.recreate", label, true, !self.is_ready(cx), create)
            }
        };
        let name = labelled(
            "sync.new-name",
            tr!("Name of the New Vault"),
            self.name.clone(),
        );
        dialog::body(dialog::WIDTH)
            .debug_selector(|| "sync.protection-dialog".to_owned())
            .child(dialog::header(title, cx))
            .child(dialog::note(intro, cx))
            .child(name)
            .child(points)
            .children(behind)
            .children(obstacle)
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(dialog::footer(
                waits.map(|waits| div().child(waits)),
                [cancel, go_on],
            ))
    }
}
