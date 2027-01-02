use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div, px,
};
use language::tr;
use onboarding::pieces::caution;
use settings_ui::ChoiceCard;
use sync::{
    Role, SyncPreferences, VaultId,
    wire::{EncryptionMode, RemoteVault, Usage},
};
use sync_client::Client;
use sync_engine::link::Server;
use ui::{SegmentedControl, Spinner, TextField, TextFieldEvent, rems_from_px};
use vault::Vault;

use crate::{
    RemoteChoice, SyncServices, VaultSync,
    dialog::{self, press, quiet_button},
    exclude_dialog::{ExcludeDialog, synced_bytes},
    existing_vaults::{Existing, ExistingVaults},
    form::{button, labelled, space},
    sentence,
    unlock::open_keys,
};

const LIST_HEIGHT: f32 = 300.;
/// For the line around the chosen vault, which a list would cut off.
const LINE: f32 = 2.;

/// What the account has room for, and what the folder would send.
#[derive(Clone, Copy)]
pub(crate) struct Room {
    account: Usage,
    pub folder: u64,
}

impl Room {
    pub fn read(client: &Client, vault: &Vault, preferences: &SyncPreferences) -> Option<Self> {
        let account = client.usage().unwrap_or_else(|error| {
            log::warn!("cannot read the limits of the account: {error}");
            None
        })?;
        Some(Self {
            account,
            folder: synced_bytes(&vault.snapshot(), preferences),
        })
    }

    pub fn left(self) -> Option<u64> {
        let Usage { bytes, .. } = self.account;
        Some(bytes.limit?.saturating_sub(bytes.used))
    }

    pub fn lacks_space(self) -> bool {
        self.left().is_some_and(|left| self.folder > left)
    }

    /// Why the account cannot have one more vault, if so.
    pub fn lacks_vaults(self) -> Option<String> {
        let Usage { vaults, .. } = self.account;
        let limit = vaults.limit.filter(|_| vaults.is_reached())?;
        Some(tr!(
            "This account has {used} of {limit} vaults, so there is no room for a new one. \
             Vaults that other people share with you do not count.",
            used = vaults.used
        ))
    }

    /// Why a new vault for the folder does not work out, if so.
    fn obstacle(self) -> Option<String> {
        if let Some(words) = self.lacks_vaults() {
            return Some(words);
        }
        let left = self.left()?;
        self.lacks_space().then(|| {
            tr!(
                "This folder has {folder} and the account has {left} left. What does not fit \
                 waits on this computer.",
                folder = space(self.folder),
                left = space(left)
            )
        })
    }
}

/// Which vault on the server this folder becomes, as the content of a dialog.
pub(crate) struct VaultChoice {
    sync: WeakEntity<VaultSync>,
    vaults: Option<ExistingVaults>,
    /// Whether the person still has to say if the folder is the vault with the same name.
    is_asking: bool,
    /// The answer to that.
    is_same: Option<bool>,
    is_existing: bool,
    /// Which of the vaults on the server it is.
    chosen: Option<VaultId>,
    /// Whether this folder has no notes of the person yet.
    is_folder_new: bool,
    /// Nothing on a server without plans.
    room: Option<Room>,
    excluding: Option<Subscription>,
    name: Entity<TextField>,
    mode: EncryptionMode,
    /// What the field held before the person wrote in it.
    first_name: String,
    is_busy: bool,
    problem: Option<SharedString>,
    task: Task<()>,
    _submits: Subscription,
}

impl EventEmitter<DismissEvent> for VaultChoice {}

impl Focusable for VaultChoice {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

/// A vault of the person with no notes, such as one from a try that stopped half way.
pub(crate) fn is_empty(vault: &RemoteVault) -> bool {
    vault.role == Role::Owner && vault.storage_used_bytes == Some(0)
}

/// Two vaults with one name look alike in the list, and the wrong choice combines them.
pub(crate) fn free_name<'a>(
    name: &str,
    vaults: impl Iterator<Item = &'a RemoteVault> + Clone,
) -> Option<String> {
    let is_taken = |name: &str| {
        let mut names = vaults.clone().map(|vault| vault.name.trim());
        names.any(|taken| taken.to_lowercase() == name.to_lowercase())
    };
    is_taken(name).then(|| {
        (2..)
            .map(|number| format!("{name} {number}"))
            .find(|name| !is_taken(name))
    })?
}

/// Who can read a new vault, as two answers of which one is chosen.
pub(crate) fn protection<C: Fn(&mut Window, &mut App) + 'static>(
    chosen: EncryptionMode,
    choose: impl Fn(EncryptionMode) -> C,
    cx: &App,
) -> Div {
    let modes = [
        (
            "sync.mode-standard",
            EncryptionMode::Managed,
            tr!("Standard"),
            tr!(
                "Whoever runs the server can read your notes. A forgotten password does not cost \
                 you the vault."
            ),
        ),
        (
            "sync.mode-private",
            EncryptionMode::EndToEnd,
            tr!("Private"),
            tr!(
                "Notes are encrypted here, with a key that the server does not keep. Without the \
                 password and the recovery key, nobody can open them again."
            ),
        ),
    ];
    let cards = modes.map(|(id, mode, title, detail)| {
        ChoiceCard::new(id, title, detail, chosen == mode).on_choose(choose(mode))
    });
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(8.))
        .children(cards)
        .child(dialog::note(
            tr!("To change this later, Pitaya makes a new vault and sends the notes again."),
            cx,
        ))
}

impl VaultChoice {
    /// `name` is what a new vault is called at first.
    pub(crate) fn new(
        sync: WeakEntity<VaultSync>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| TextField::new(tr!("Vault Name"), window, cx));
        field.update(cx, |field, cx| field.set_text(name, cx));
        let submits = cx.subscribe_in(&field, window, Self::follow);
        let mut this = Self {
            sync,
            vaults: None,
            is_asking: false,
            is_same: None,
            is_existing: false,
            chosen: None,
            is_folder_new: false,
            room: None,
            excluding: None,
            name: field,
            mode: EncryptionMode::Managed,
            first_name: name.to_owned(),
            is_busy: false,
            problem: None,
            task: Task::ready(()),
            _submits: submits,
        };
        this.load(cx);
        this
    }

    fn follow(
        &mut self,
        _: &Entity<TextField>,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Submitted if !self.is_asking => self.turn_on(window, cx),
            TextFieldEvent::Changed => cx.notify(),
            TextFieldEvent::Submitted | TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let Some(account) = sync.read(cx).account().cloned() else {
            return;
        };
        let vault = sync.read(cx).open_vault();
        let Some(vault) = vault.map(|vault| vault.read(cx).vault().clone()) else {
            return;
        };
        self.problem = None;
        let vaults = ExistingVaults::load(account.read(cx), vault.location(), cx);
        let client = account.read(cx).client().clone();
        let preferences = sync.read(cx).link().map(|link| link.preferences.clone());
        let about_folder = cx.background_spawn(async move {
            let room = Room::read(&client, &vault, &preferences.unwrap_or_default());
            (onboarding::is_untouched(&vault), room)
        });
        self.task = cx.spawn(async move |this, cx| {
            let vaults = vaults.await;
            let (is_folder_new, room) = about_folder.await;
            this.update(cx, |this, cx| {
                match vaults {
                    Ok(vaults) => {
                        this.is_folder_new = is_folder_new;
                        this.room = room;
                        this.is_existing = is_folder_new && !vaults.groups.is_empty();
                        this.is_asking =
                            !is_folder_new && vaults.namesake(&this.first_name).is_some();
                        if this.name.read(cx).text(cx) == this.first_name
                            && let Some(name) =
                                free_name(&this.first_name, vaults.iter().map(|known| &known.vault))
                        {
                            this.name.update(cx, |field, cx| field.set_text(&name, cx));
                        }
                        this.vaults = Some(vaults);
                    }
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn remote(&self, cx: &App) -> Option<RemoteChoice> {
        self.vaults.as_ref()?;
        if self.is_existing {
            return self
                .chosen()
                .map(|known| RemoteChoice::Existing(known.vault.id.clone()));
        }
        let name = self.name.read(cx).text(cx).trim().to_owned();
        let mode = self.mode;
        (!name.is_empty()).then_some(RemoteChoice::New { name, mode })
    }

    fn chosen(&self) -> Option<&Existing> {
        let known = self.vaults.as_ref()?.get(self.chosen.as_ref()?)?;
        known.obstacle.is_none().then_some(known)
    }

    /// Whether only the account can open the vault, with its keys.
    fn is_private(&self, remote: &RemoteChoice) -> bool {
        let mode = match remote {
            RemoteChoice::New { mode, .. } => Some(*mode),
            RemoteChoice::Existing(id) => {
                let known = self.vaults.as_ref().and_then(|vaults| vaults.get(id));
                known.map(|known| known.vault.encryption_mode)
            }
        };
        mode == Some(EncryptionMode::EndToEnd)
    }

    fn turn_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let remote = self.remote(cx).filter(|_| !self.is_busy);
        let Some((sync, remote)) = self.sync.upgrade().zip(remote) else {
            return;
        };
        let account = sync.read(cx).account().cloned();
        let Some(account) = account.filter(|_| self.is_private(&remote)) else {
            return self.link(remote, cx);
        };
        let keys = open_keys(&account, window, cx);
        self.task = cx.spawn(async move |this, cx| {
            if keys.await {
                this.update(cx, |this, cx| this.link(remote, cx)).ok();
            }
        });
    }

    fn link(&mut self, remote: RemoteChoice, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        self.is_busy = true;
        self.problem = None;
        let linked = sync.update(cx, |sync, cx| sync.turn_on(remote, cx));
        self.task = cx.spawn(async move |this, cx| {
            let linked = linked.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                this.problem = linked.err();
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn change(
        cx: &Context<Self>,
        act: impl Fn(&mut Self) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        press(cx, move |this, _, cx| {
            act(this);
            this.problem = None;
            cx.notify();
        })
    }

    fn new_vault(&self, cx: &Context<Self>) -> [Div; 2] {
        let protection = protection(
            self.mode,
            |mode| Self::change(cx, move |this| this.mode = mode),
            cx,
        );
        [
            labelled(
                "sync.vault-name",
                tr!("Name on the Server"),
                self.name.clone(),
            ),
            labelled("sync.protection", tr!("Protection"), protection),
        ]
    }

    /// Goes on after the question about the vault with the same name.
    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vaults = self.vaults.as_ref();
        let namesake = vaults.and_then(|vaults| vaults.namesake(&self.first_name));
        let Some((is_same, namesake)) = self.is_same.zip(namesake) else {
            return;
        };
        if is_same {
            self.chosen = Some(namesake.vault.id.clone());
            self.is_existing = true;
            self.turn_on(window, cx);
        } else {
            self.is_asking = false;
            self.is_existing = false;
            self.chosen = None;
            window.focus(&self.name.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn question(&self, namesake: &Existing, cx: &Context<Self>) -> [Div; 2] {
        let name = &namesake.vault.name;
        let answers = [
            (
                "sync.is-same",
                true,
                tr!("It Is the Same"),
                tr!("Combines the two. No text is lost."),
            ),
            (
                "sync.is-another",
                false,
                tr!("It Is Another"),
                tr!("Goes on with a separate vault."),
            ),
        ];
        let cards = answers.map(|(id, is_same, title, detail)| {
            ChoiceCard::new(id, title, detail, self.is_same == Some(is_same))
                .on_choose(Self::change(cx, move |this| this.is_same = Some(is_same)))
        });
        let mut words = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(4.))
            .child(div().child(tr!(
                "There is already a vault named {name}. Is this folder the same one?"
            )))
            .child(dialog::note(namesake.detail(), cx));
        if self.is_same == Some(true) {
            words = words.children(self.consequences(namesake, cx));
        }
        let list = div().flex().flex_col().gap(rems_from_px(8.));
        [words, list.children(cards)]
    }

    /// What the person has to know before the notes of this folder go into a vault.
    fn consequences(&self, existing: &Existing, cx: &Context<Self>) -> Option<Div> {
        let vault = &existing.vault;
        let name = &vault.name;
        if existing.is_read_only() {
            let words = tr!("You can only read {name}, so you cannot write in this folder.");
            if self.is_folder_new {
                return Some(dialog::note(words, cx));
            }
            let words = format!(
                "{words} {}",
                tr!(
                    "Your own notes stay on this computer. Where both have the same note, yours \
                     goes to Recovered Texts."
                )
            );
            return Some(caution(words, cx).mt_0());
        }
        if self.is_folder_new {
            return None;
        }
        let people = vault.member_count.filter(|count| *count > 1);
        let people = people
            .map(|count| tr!("The {count} people of {name} will get the notes of this folder."));
        let is_open = vault.encryption_mode == EncryptionMode::Managed;
        let server = is_open.then(|| tr!("Whoever runs the server can read the notes of {name}."));
        let words: Vec<_> = [people, server].into_iter().flatten().collect();
        (!words.is_empty()).then(|| dialog::note(words.join(" "), cx))
    }

    fn vault_list(&self, vaults: &ExistingVaults, cx: &Context<Self>) -> [Div; 2] {
        let mut place = 0;
        let groups = vaults.groups.iter().map(|group| {
            let cards = group.vaults.iter().map(|existing| {
                let id = existing.vault.id.clone();
                let is_chosen = self.chosen.as_ref() == Some(&id);
                let card = ChoiceCard::new(
                    format!("sync.vault-{place}"),
                    existing.vault.name.clone(),
                    existing.detail(),
                    is_chosen,
                );
                place += 1;
                match existing.obstacle {
                    Some(_) => card.disabled(),
                    None => {
                        card.on_choose(Self::change(cx, move |this| this.chosen = Some(id.clone())))
                    }
                }
            });
            let cards: Vec<_> = cards.collect();
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(8.))
                .child(dialog::part_title(group.title.clone()))
                .children(cards)
        });
        let groups: Vec<_> = groups.collect();
        let list = div()
            .id("sync.vaults")
            .p(px(LINE))
            .m(px(-LINE))
            .max_h(rems_from_px(LIST_HEIGHT))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .children(groups);
        let what = match self.is_folder_new {
            true => tr!("This folder is empty. The notes of the vault come here."),
            false => tr!("Files that are here and on the server are combined. No text is lost."),
        };
        let is_combined = self.is_folder_new || !self.chosen().is_some_and(Existing::is_read_only);
        let words = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .children(is_combined.then(|| dialog::note(what, cx)))
            .children(
                self.chosen()
                    .and_then(|existing| self.consequences(existing, cx)),
            );
        [div().child(list), words]
    }

    fn obstacle(&self) -> Option<String> {
        self.room.filter(|_| !self.is_existing)?.obstacle()
    }

    /// Lets the person leave out what does not fit.
    fn exclude(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = self.room.and_then(Room::left);
        let Some(dialog) = ExcludeDialog::new(self.sync.clone(), left, window, cx) else {
            return;
        };
        // Before it opens, because it is gone when the others hear that it closes.
        self.excluding = Some(cx.subscribe(&dialog, |this, _, _: &DismissEvent, cx| {
            let Some(sync) = this.sync.upgrade() else {
                return;
            };
            let sync = sync.read(cx);
            if let (Some(room), Some(files), Some(link)) =
                (&mut this.room, sync.local_files(cx), sync.link())
            {
                room.folder = synced_bytes(&files, &link.preferences);
            }
            cx.notify();
        }));
        ExcludeDialog::show(dialog, window, cx);
    }

    /// The page with the plans, when the plan is in the way.
    fn plans(&self, cx: &App) -> Option<Div> {
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        let is_official = sync.link()?.server == Server::Official;
        let is_limited = is_official && self.obstacle().is_some();
        if sync.plan_block().is_none() && !is_limited {
            return None;
        }
        let page = cx.global::<SyncServices>().plans.clone()?;
        let open = move |_: &mut Window, cx: &mut App| cx.open_url(&page);
        Some(quiet_button("sync.plans", tr!("See Plans"), false, open))
    }
}

impl Render for VaultChoice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div().flex().flex_col().gap(rems_from_px(16.));
        let problem = self.problem.clone().map(|text| dialog::problem(text, cx));
        let cancel = press(cx, |_, _, cx| cx.emit(DismissEvent));
        let cancel = quiet_button("sync.setup-cancel", tr!("Cancel"), self.is_busy, cancel);
        let Some(vaults) = &self.vaults else {
            let retry = self.problem.is_some().then(|| {
                let retry = press(cx, |this, _, cx| this.load(cx));
                button("sync.vaults-retry", tr!("Try Again"), true, false, retry)
            });
            let waits = retry.is_none().then(|| {
                div()
                    .flex()
                    .justify_center()
                    .py(rems_from_px(16.))
                    .child(Spinner::new("sync.vaults-wait", tr!("Loading the vaults")))
            });
            return content
                .children(waits)
                .children(problem)
                .child(dialog::buttons([cancel].into_iter().chain(retry)));
        };
        if let Some(namesake) = vaults.namesake(&self.first_name).filter(|_| self.is_asking) {
            let is_ready = !self.is_busy && self.is_same.is_some();
            let go_on = press(cx, Self::answer);
            let go_on = button("sync.answer", tr!("Continue"), true, !is_ready, go_on);
            return content
                .children(self.question(namesake, cx))
                .children(problem)
                .child(dialog::buttons([cancel, go_on]));
        }
        let this = cx.weak_entity();
        let kinds = (!vaults.groups.is_empty()).then(|| {
            let kinds = SegmentedControl::new(
                "sync.vault-kind",
                tr!("Vault on the server"),
                [tr!("New Vault"), tr!("Existing Vault")],
                usize::from(self.is_existing),
            )
            .on_select(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.is_existing = index == 1;
                    this.problem = None;
                    cx.notify();
                })
                .ok();
            });
            let kinds = div()
                .debug_selector(|| "sync.vault-kind".to_owned())
                .child(kinds);
            div().flex().justify_center().child(kinds)
        });
        let nothing_there = (self.is_folder_new && vaults.groups.is_empty()).then(|| {
            dialog::note(
                tr!(
                    "This account has no vaults yet. To get notes from another computer, turn on \
                     sync there first, with this account."
                ),
                cx,
            )
        });
        let parts = match self.is_existing {
            true => self.vault_list(vaults, cx),
            false => self.new_vault(cx),
        };
        let is_ready = !self.is_busy && self.remote(cx).is_some();
        let label = match self.chosen().filter(|_| self.is_existing) {
            Some(existing) if existing.is_read_only() && !self.is_folder_new => {
                tr!("Combine Anyway")
            }
            Some(_) if !self.is_folder_new => tr!("Combine"),
            _ => tr!("Turn On Sync"),
        };
        let turn_on = press(cx, Self::turn_on);
        let turn_on = button("sync.turn-on", label, true, !is_ready, turn_on);
        let obstacle = self.obstacle().filter(|_| self.problem.is_none());
        let obstacle = obstacle.map(|words| {
            let words = caution(words, cx).mt_0();
            words.debug_selector(|| "sync.no-room".to_owned())
        });
        let lacks_space = obstacle.is_some() && self.room.is_some_and(Room::lacks_space);
        let has_vaults = self
            .room
            .is_some_and(|room| !room.account.vaults.is_reached());
        let exclude = (lacks_space && has_vaults).then(|| {
            let exclude = press(cx, Self::exclude);
            let label = tr!("Choose What Stays Here…");
            div()
                .flex()
                .child(button("sync.exclude", label, false, self.is_busy, exclude))
        });
        content
            .children(kinds)
            .children(nothing_there)
            .children(parts)
            .children(obstacle)
            .children(exclude)
            .children(problem)
            .child(dialog::buttons(
                [cancel].into_iter().chain(self.plans(cx)).chain([turn_on]),
            ))
    }
}
