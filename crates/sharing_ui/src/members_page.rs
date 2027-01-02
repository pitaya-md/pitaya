use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Div, Entity, Image, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Task, WeakEntity, Window, div, px,
};
use jiff::Timestamp;
use language::{Text, tr};
use rustc_hash::FxHashMap;
use settings::Entry;
use settings_ui::{
    PageGroup, SettingsPage, SettingsPages, SettingsRow, SettingsSection, VaultConfig, open_dialog,
};
use sync::{
    Fingerprint, PathRule, Role, SyncPath, SyncRules, TeamId, UserId, leftover_comment_rules,
    missing_comment_rules, notes_path,
    wire::{Capabilities, EncryptionMode, Member, VaultOverview},
};
use sync_client::{PublicLink, SettingsChange, VaultFiles};
use sync_engine::ChangedKey;
use sync_ui::{
    VaultSync,
    dialog::press,
    form::{button, buttons, confirm, face, field, time},
    read_photo,
};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, ControlSize, IconName, Label, LabelSize,
    SegmentedControl, Switch, TextField, TextFieldEvent, ThemeContext, Tone, rems_from_px,
    show_alert,
};
use vault::VaultPath;

use crate::{
    GroupDialog, InviteDialog, NotChanged, PersonDialog, PublicLinks, TeamTemplates,
    change::Change, name_of, name_of_id, names_of, note_name,
    public_templates_view::PublicTemplatesView, role_name,
};

pub(crate) const PAGE: &str = "members";
/// From how many people on it takes a search to find one.
const MANY_PEOPLE: usize = 8;
const PHOTO_SIZE: f32 = 28.;
/// How many members of a group its row names.
const MOST_MEMBERS: usize = 4;

/// Something short about a row or a section that nobody can press.
fn pill(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px(rems_from_px(8.))
        .rounded_full()
        .bg(cx.theme().colors.fill_selected)
        .child(
            Label::new(text)
                .size(LabelSize::Small)
                .tone(Tone::Secondary),
        )
}

pub(crate) fn register(cx: &mut App) {
    let page = SettingsPage::for_vault(
        PAGE,
        tr!("People"),
        IconName::Users,
        |config, window, cx| {
            let config = config.clone();
            cx.new(|cx| MembersPage::new(&config, window, cx))
        },
    );
    let page = page.group(PageGroup::Sync, 2).entries(|_| {
        vec![Entry {
            id: "members.invite".into(),
            section: tr!("People").into(),
            label: tr!("Invite People").into(),
            description: tr!("Shares this vault with other people").into(),
            keywords: [
                tr!("share"),
                tr!("group"),
                tr!("guest"),
                tr!("role"),
                tr!("access"),
            ]
            .map(Into::into)
            .into(),
        }]
    });
    SettingsPages::register([page], cx);
}

/// What the dialogs have to know about the server.
#[derive(Clone, Debug)]
pub(crate) struct Server {
    pub sends_email: bool,
    pub takes_guests: bool,
    /// Whether the key of the vault goes from person to person.
    pub is_private: bool,
    /// The team that the vault belongs to.
    pub team: Option<TeamId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    People,
    Groups,
    Rules,
}

/// Who shares the vault, and what its managers decide about that.
pub struct MembersPage {
    /// A strong handle would keep the vault open.
    sync: WeakEntity<VaultSync>,
    change: Entity<Change>,
    part: Part,
    search: Entity<TextField>,
    domains: Entity<TextField>,
    /// The domains that the server had when the field was filled.
    known_domains: Option<Vec<String>>,
    public_templates: Option<Entity<PublicTemplatesView>>,
    public_links: Option<Entity<PublicLinks>>,
    /// Why the notes that a person took off the web are still there.
    link_problem: Option<SharedString>,
    server: Option<Capabilities>,
    encryption: Option<EncryptionMode>,
    team: Option<TeamId>,
    /// The photos of the members by their path on the server, also those that did not arrive.
    photos: FxHashMap<String, Option<Arc<Image>>>,
    _asking: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl MembersPage {
    pub fn new(config: &Entity<VaultConfig>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sync = VaultSync::of_config(config, cx);
        let weak = sync
            .as_ref()
            .map_or_else(WeakEntity::new_invalid, Entity::downgrade);
        let change = cx.new(|_| Change::new(weak.clone()));
        let search = cx.new(|cx| {
            TextField::search(tr!("Find People"), window, cx)
                .placeholder(tr!("Name, email or group"))
                .size(ControlSize::Small)
        });
        let domains = cx.new(|cx| {
            TextField::new(tr!("Allowed Email Domains"), window, cx).placeholder("example.com")
        });
        let mut subscriptions = vec![
            cx.observe(&change, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh(cx);
                }
            }),
            cx.subscribe(&search, |_, _, _, cx| cx.notify()),
            cx.subscribe(&domains, |this, _, event, cx| match event {
                TextFieldEvent::Submitted => this.save_domains(cx),
                _ => cx.notify(),
            }),
        ];
        if let Some(sync) = &sync {
            subscriptions.push(cx.observe(sync, |this, sync, cx| this.follow(&sync, cx)));
        }
        let mut this = Self {
            sync: weak,
            change,
            part: Part::People,
            search,
            domains,
            known_domains: None,
            public_templates: None,
            public_links: None,
            link_problem: None,
            server: None,
            encryption: None,
            team: None,
            photos: FxHashMap::default(),
            _asking: Task::ready(()),
            _subscriptions: subscriptions,
        };
        if let Some(sync) = sync {
            this.follow(&sync, cx);
            this.ask_server(&sync, cx);
        }
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            sync.update(cx, |sync, cx| sync.refresh_sharing(cx));
        }
    }

    fn ask_server(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let Some(files) = sync.read(cx).files() else {
            return;
        };
        let answer = cx.background_spawn(async move {
            let client = files.client();
            (client.capabilities(), client.vault(files.vault()))
        });
        self._asking = cx.spawn(async move |this, cx| {
            let (server, vault) = answer.await;
            this.update(cx, |this, cx| {
                this.server = server.ok();
                let vault = vault.ok();
                this.encryption = vault.as_ref().map(|vault| vault.encryption_mode);
                this.team = vault.and_then(|vault| vault.team_id);
                cx.notify();
            })
            .ok();
        });
    }

    fn follow(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        if self.server.is_none() {
            self.ask_server(sync, cx);
        }
        if let Some(account) = sync.read(cx).account().cloned() {
            account.update(cx, |account, cx| account.load(cx));
        }
        self.ask_photos(sync, cx);
        if self.public_templates.is_none()
            && let Some(open) = sync.read(cx).open_vault()
        {
            let (templates, sync) = (TeamTemplates::of(&open, cx), self.sync.clone());
            let view = cx.new(|cx| PublicTemplatesView::new(&templates, sync, cx));
            self.public_templates = Some(view);
        }
        if self.public_links.is_none()
            && let Some(open) = sync.read(cx).open_vault()
        {
            let links = PublicLinks::of(&open, cx);
            links.update(cx, PublicLinks::look_again);
            cx.observe(&links, |_, _, cx| cx.notify()).detach();
            self.public_links = Some(links);
        }
        let overview = sync.read(cx).overview();
        let domains = overview.map(|overview| overview.settings.allowed_email_domains.clone());
        if domains.is_some() && domains != self.known_domains {
            let text = domains.iter().flatten().cloned().collect::<Vec<_>>();
            self.domains
                .update(cx, |field, cx| field.set_text(&text.join(", "), cx));
            self.known_domains = domains;
        }
        cx.notify();
    }

    fn ask_photos(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let sync = sync.read(cx);
        let Some(files) = sync.files() else {
            return;
        };
        let photos = sync
            .members()
            .iter()
            .filter_map(|member| member.photo.clone());
        let new: Vec<_> = photos
            .filter(|path| !self.photos.contains_key(path))
            .collect();
        for path in new {
            self.photos.insert(path.clone(), None);
            let (files, asked) = (files.clone(), path.clone());
            let photo = cx.background_spawn(async move { read_photo(files.client(), &asked) });
            cx.spawn(async move |this, cx| {
                let photo = photo.await;
                this.update(cx, |this, cx| {
                    this.photos.insert(path, photo);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// The key of the account, as this device holds it.
    pub fn own_key(&self, cx: &App) -> Option<Fingerprint> {
        Self::own_key_in(self.sync.upgrade()?.read(cx), cx)
    }

    fn own_key_in(sync: &VaultSync, cx: &App) -> Option<Fingerprint> {
        sync.account()?.read(cx).signed_in()?.key
    }

    /// The key that the server names for this account, when it is not the one on this device.
    pub fn false_key(&self, cx: &App) -> Option<Fingerprint> {
        Self::false_key_in(self.sync.upgrade()?.read(cx), cx)
    }

    fn false_key_in(sync: &VaultSync, cx: &App) -> Option<Fingerprint> {
        let own = sync.account()?.read(cx).signed_in()?;
        let mut members = sync.members().iter();
        let named = members.find(|member| member.user_id == own.user_id)?;
        let named = named.public_key?.fingerprint();
        (Some(named) != own.key).then_some(named)
    }

    pub fn problem(&self, cx: &App) -> Option<SharedString> {
        self.change.read(cx).problem().cloned()
    }

    fn cancel_invite(&mut self, id: String, cx: &mut Context<Self>) {
        self.change.update(cx, |change, cx| {
            let cancel = move |files: &sync_client::VaultFiles| {
                files.client().cancel_invite(files.vault(), &id)
            };
            change.run(cancel, |(), _| {}, cx);
        });
    }

    /// Takes a person out of the vault when the user agrees.
    pub fn remove(
        &mut self,
        member: &Member,
        is_own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let links = self.public_links.as_ref().filter(|_| !is_own);
        let links = links.map(|links| {
            let links = links.read(cx).made_by(&member.user_id);
            links.cloned().collect::<Vec<_>>()
        });
        let links = links.unwrap_or_default();
        if !links.is_empty() {
            return self.remove_author(member, links, window, cx);
        }
        let answer = if is_own {
            confirm(
                tr!("Leave this vault?"),
                tr!("It stops syncing. The notes that are on this computer stay here."),
                tr!("Leave").as_str(),
                window,
                cx,
            )
        } else {
            confirm(
                tr!("Remove {name}?", name = name_of(member)),
                tr!(
                    "New changes no longer reach this person. The notes on their devices stay \
                     there."
                ),
                tr!("Remove").as_str(),
                window,
                cx,
            )
        };
        let member = member.user_id.clone();
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| this.remove_now(member, Vec::new(), cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Someone else's notes stay on the web after they left, so a person decides about them.
    fn remove_author(
        &mut self,
        member: &Member,
        links: Vec<PublicLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = names_of(links.iter().map(|link| note_name(&link.path)));
        let button = |label: Text, role| AlertButton {
            label: label.into(),
            role,
        };
        let alert = Alert {
            title: tr!("Remove {name}?", name = name_of(member)).into(),
            message: tr!(
                "New changes no longer reach this person. The notes on their devices stay \
                 there.\n\nThey put these notes on the web: {names}. If you do not stop \
                 publishing them, their pages stay as they are until you decide on the People \
                 page."
            )
            .into(),
            buttons: vec![
                button(tr!("Remove and Stop Publishing"), ButtonRole::Destructive),
                button(tr!("Remove"), ButtonRole::Destructive),
                button(tr!("Cancel"), ButtonRole::Cancel),
            ],
        };
        let answer = show_alert(&alert, window, cx);
        let member = member.user_id.clone();
        cx.spawn(async move |this, cx| {
            let stops = match answer.await {
                Some(0) => true,
                Some(1) => false,
                _ => return,
            };
            this.update(cx, |this, cx| {
                if let Some(public) = &this.public_links {
                    public.update(cx, |public, _| public.author_leaves(&links));
                }
                let links = if stops { links } else { Vec::new() };
                this.remove_now(member, links, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The links end only after the member is gone, who could otherwise make them again.
    fn remove_now(&mut self, member: UserId, links: Vec<PublicLink>, cx: &mut Context<Self>) {
        self.link_problem = None;
        let (this, public) = (cx.weak_entity(), self.public_links.clone());
        self.change.update(cx, |change, cx| {
            let remove =
                move |files: &VaultFiles| files.client().remove_member(files.vault(), &member);
            let stop = move |(), cx: &mut App| {
                if let Some(public) = public {
                    Self::stop_links(&this, &public, links, cx);
                }
            };
            change.run(remove, stop, cx);
        });
    }

    fn stop_publishing(&mut self, links: Vec<PublicLink>, cx: &mut Context<Self>) {
        let Some(public) = self.public_links.clone() else {
            return;
        };
        self.link_problem = None;
        Self::stop_links(&cx.weak_entity(), &public, links, cx);
        cx.notify();
    }

    /// The links stop also when the page is gone. A message then says what did not work.
    fn stop_links(
        this: &WeakEntity<Self>,
        public: &Entity<PublicLinks>,
        links: Vec<PublicLink>,
        cx: &mut App,
    ) {
        for link in links {
            let stopped = public.update(cx, |public, cx| public.stop(&link, cx));
            let (this, public) = (this.clone(), public.clone());
            cx.spawn(async move |cx| {
                if let Err(problem) = stopped.await {
                    let name = note_name(&link.path);
                    let problem =
                        SharedString::from(tr!("“{name}” is still on the web. {problem}"));
                    let shown = this.update(cx, |this, cx| {
                        this.link_problem = Some(problem.clone());
                        cx.notify();
                    });
                    if shown.is_err() {
                        public.update(cx, |_, cx| cx.emit(NotChanged(problem)));
                    }
                }
            })
            .detach();
        }
    }

    /// The notes on the web whose pages wait for a decision.
    fn held_section(&self, cx: &Context<Self>) -> Option<SettingsSection> {
        let links = self.public_links.as_ref()?;
        let held = links.read(cx).held(cx);
        if held.is_empty() && self.link_problem.is_none() {
            return None;
        }
        let rows = held.into_iter().map(|(link, hold)| {
            let (kept, stopped) = (link.clone(), link.clone());
            let links = links.downgrade();
            let keep = move |_: &mut Window, cx: &mut App| {
                links.update(cx, |links, cx| links.keep(&kept, cx)).ok();
            };
            let stop = press(cx, move |this, _, cx| {
                this.stop_publishing(vec![stopped.clone()], cx);
            });
            SettingsRow::new(
                format!("members.held-{}", link.id),
                note_name(&link.path).to_owned(),
            )
            .description(hold.reason())
            .child(button(
                format!("members.stop-{}", link.path),
                tr!("Stop Publishing"),
                false,
                false,
                stop,
            ))
            .child(button(
                format!("members.keep-{}", link.path),
                tr!("Keep Publishing"),
                false,
                false,
                keep,
            ))
        });
        let problem = self.link_problem.as_ref();
        let problem = problem.map(|problem| buttons("members.link-problem", Some(problem), []));
        Some(
            SettingsSection::new(tr!("Should These Notes Stay on the Web?"))
                .children(rows)
                .children(problem)
                .footer(tr!(
                    "Until you decide, the pages stay as they are and do not follow the notes. \
                     After you stop one, its link works for nobody."
                )),
        )
    }

    fn change_vault(&mut self, settings: SettingsChange, cx: &mut Context<Self>) {
        self.change.update(cx, |change, cx| {
            change.run(
                move |files| files.client().change_vault(files.vault(), &settings),
                |_, _| {},
                cx,
            );
        });
    }

    fn typed_domains(&self, cx: &App) -> Vec<String> {
        let text = self.domains.read(cx).text(cx).to_lowercase();
        let domains = text.split([',', ' ', ';']).map(|domain| {
            let domain = domain.trim();
            domain.strip_prefix('@').unwrap_or(domain).to_owned()
        });
        domains.filter(|domain| !domain.is_empty()).collect()
    }

    fn save_domains(&mut self, cx: &mut Context<Self>) {
        let domains = self.typed_domains(cx);
        if Some(&domains) != self.known_domains.as_ref() {
            self.change_vault(
                SettingsChange {
                    allowed_email_domains: Some(domains),
                    ..SettingsChange::default()
                },
                cx,
            );
        }
    }

    fn protect_comments(&mut self, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let Some(seen) = sync
            .read(cx)
            .overview()
            .map(|overview| missing_comment_rules(&overview.rules))
        else {
            return;
        };
        self.change.update(cx, |change, cx| {
            let protect = move |files: &sync_client::VaultFiles| {
                files.client().repair_comment_rules(files.vault(), &seen)
            };
            change.run(protect, |(), _| {}, cx);
        });
    }

    fn open_comments(&mut self, rule: PathRule, window: &mut Window, cx: &mut Context<Self>) {
        let notes = notes_path(&rule.path).unwrap_or(&rule.path);
        let title = match notes.strip_suffix('/') {
            Some(folder) => tr!("Remove the restriction of the comments in “{folder}”?"),
            None => tr!(
                "Remove the restriction of the comments of “{note}”?",
                note = note_name(notes)
            ),
        };
        let answer = confirm(
            title,
            tr!(
                "Comments that were deleted here can have earlier versions on the server. \
                 Everyone in the vault can then read those versions."
            )
            .to_owned(),
            tr!("Remove Restriction").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update(cx, |this, cx| {
                let remove = move |files: &VaultFiles| {
                    files.client().remove_leftover_rule(files.vault(), &rule)
                };
                this.change
                    .update(cx, |change, cx| change.run(remove, |(), _| {}, cx));
            })
            .ok();
        })
        .detach();
    }

    /// The deleted notes that only some members may still read on the server.
    fn restricted_without_note(sync: &VaultSync, cx: &App) -> Vec<SyncPath> {
        let Some((overview, open)) = sync.overview().zip(sync.open_vault()) else {
            return Vec::new();
        };
        let Some(preferences) = sync.linked_preferences() else {
            return Vec::new();
        };
        let excluded = SyncRules::new(preferences.clone());
        let files = open.read(cx).files();
        let is_missing = |path: &SyncPath| {
            let place = VaultPath::parse(path.as_str());
            place.is_ok_and(|place| files.entry(&place).is_none())
        };
        let rules = overview.rules.items.iter();
        rules
            .filter(|rule| rule.restricted && !rule.is_for_comments())
            .filter_map(|rule| rule.path.parse().ok())
            .filter(|path: &SyncPath| !excluded.excludes_path(path.as_str()) && is_missing(path))
            .collect()
    }

    fn open_versions(&mut self, path: SyncPath, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            tr!(
                "Remove the restriction of “{note}”?",
                note = note_name(path.as_str())
            ),
            tr!(
                "Everyone in the vault can then read the earlier versions of this deleted note, \
                 and restore it."
            )
            .to_owned(),
            tr!("Remove Restriction").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update(cx, |this, cx| {
                let remove = move |files: &VaultFiles| {
                    let is_back = files.info(&path)?.is_some_and(|file| !file.deleted);
                    if is_back {
                        return Ok(());
                    }
                    let remove = |rule: &mut PathRule| *rule = PathRule::none(path.as_str());
                    let client = files.client();
                    client.change_path_rule(files.vault(), path.as_str(), remove)
                };
                this.change
                    .update(cx, |change, cx| change.run(remove, |(), _| {}, cx));
            })
            .ok();
        })
        .detach();
    }

    fn trust(
        &mut self,
        changed: ChangedKey,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = confirm(
            tr!("Is this the key of {name}?"),
            tr!(
                "Ask {name} by phone or in person for the security code on their Account page. \
                 Go on only if it is\n{code}",
                code = changed.offered
            ),
            tr!("It Is the Same").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    if let Some(sync) = this.sync.upgrade() {
                        sync.read(cx).trust_key(changed);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn dialog_server(&self) -> Server {
        let server = self.server.as_ref();
        Server {
            sends_email: server.is_none_or(|server| server.email),
            takes_guests: server.is_none_or(|server| server.guests),
            is_private: self.is_private(),
            team: self.team.clone(),
        }
    }

    /// While the server did not say it, the vault counts as private.
    fn is_private(&self) -> bool {
        self.encryption != Some(EncryptionMode::Managed)
    }

    fn open_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            let server = self.dialog_server();
            let dialog = cx.new(|cx| InviteDialog::new(&sync, server, window, cx));
            open_dialog(tr!("Invite People"), dialog, window, cx);
        }
    }

    fn open_person(&mut self, id: &UserId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let mut members = sync.read(cx).members().iter();
        let Some(member) = members.find(|member| member.user_id == *id).cloned() else {
            return;
        };
        let (page, is_private) = (cx.weak_entity(), self.is_private());
        let dialog = cx.new(|cx| PersonDialog::new(page, &sync, member, is_private, cx));
        open_dialog(tr!("Person"), dialog, window, cx);
    }

    fn open_group(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.upgrade() {
            let photos = self.photos.clone();
            let dialog = cx.new(|cx| GroupDialog::new(&sync, id, photos, window, cx));
            open_dialog(tr!("Group"), dialog, window, cx);
        }
    }

    fn off_section(is_linked: bool) -> SettingsSection {
        let (title, text) = if is_linked {
            (
                tr!("Not Connected"),
                tr!("Who shares the vault shows here once sync reaches the server."),
            )
        } else {
            (
                tr!("This Vault Is Not Shared"),
                tr!("To share it, first turn on Sync This Vault on the Sync page."),
            )
        };
        SettingsSection::untitled().child(SettingsRow::new("members.off", title).description(text))
    }

    /// It comes from this device and shows without access to the vault too, because someone who waits
    /// for access is asked for it.
    fn own_key_section(sync: &VaultSync, cx: &App) -> Option<SettingsSection> {
        let own = Self::own_key_in(sync, cx)?;
        let row = SettingsRow::new("members.own-key", tr!("On This Computer"))
            .description(own.to_string());
        let section = SettingsSection::new(tr!("Your Security Code")).child(row);
        let Some(named) = Self::false_key_in(sync, cx) else {
            return Some(section.footer(tr!(
                "Whoever manages the vault may ask for it. Read it to them by phone or in person."
            )));
        };
        let warning = SettingsRow::new(
            "members.false-key",
            tr!("The Server Names Another Code for You"),
        )
        .description(named.to_string());
        Some(section.child(warning).footer(tr!(
            "If you reset your password on another device, sign out and sign in again. \
                 Otherwise the server may not be honest, and someone else could read what is \
                 shared with you. Tell the owner of the vault."
        )))
    }

    fn key_section(
        overview: &VaultOverview,
        changed: &[ChangedKey],
        cx: &Context<Self>,
    ) -> Option<SettingsSection> {
        let rows = changed.iter().map(|changed| {
            let name = name_of_id(overview, &changed.member);
            let id = format!("members.key-{}", changed.member);
            let (key, person) = (changed.clone(), name.clone());
            let trust = press(cx, move |this, window, cx| {
                this.trust(key.clone(), &person, window, cx);
            });
            SettingsRow::new(id, tr!("{name} has another key"))
                .description(tr!(
                    "Before: {known}\nNow: {offered}",
                    known = changed.known,
                    offered = changed.offered
                ))
                .child(button("members.verify", tr!("Verify…"), true, false, trust))
        });
        (!changed.is_empty()).then(|| {
            SettingsSection::new(tr!("Verify a Key"))
                .children(rows)
                .footer(tr!(
                    "This happens when someone resets their password. It can also mean that the \
                     server is not honest, so they cannot open the vault until you compare the \
                     keys."
                ))
        })
    }

    fn comments_section(overview: &VaultOverview, cx: &Context<Self>) -> Option<SettingsSection> {
        if missing_comment_rules(&overview.rules).is_empty() {
            return None;
        }
        let protect = press(cx, |this, _, cx| this.protect_comments(cx));
        let row = SettingsRow::new(
            "members.comments",
            tr!("Comments Have Other Access Than Notes"),
        )
        .description(tr!(
            "Someone may get the comments of a note that they cannot open, or miss those of a \
             note that they can"
        ))
        .child(button(
            "members.protect",
            tr!("Protect"),
            true,
            false,
            protect,
        ));
        Some(SettingsSection::new(tr!("Restricted Notes")).child(row))
    }

    fn leftover_section(overview: &VaultOverview, cx: &Context<Self>) -> Option<SettingsSection> {
        let rules = leftover_comment_rules(&overview.rules);
        let rows: Vec<_> = rules
            .into_iter()
            .map(|rule| {
                let notes = notes_path(&rule.path).unwrap_or(&rule.path);
                let name = note_name(notes).to_owned();
                let id = format!("members.open-comments-{notes}");
                let open = press(cx, move |this, window, cx| {
                    this.open_comments(rule.clone(), window, cx);
                });
                SettingsRow::new(format!("{id}-row"), name).child(button(
                    id,
                    tr!("Remove Restriction…"),
                    false,
                    false,
                    open,
                ))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            SettingsSection::new(tr!("Comments Still Restricted"))
                .children(rows)
                .footer(tr!(
                    "The notes here have no restriction of their own, but their comments do. \
                         It can protect earlier versions of comments that were deleted."
                ))
        })
    }

    fn deleted_section(sync: &VaultSync, cx: &Context<Self>) -> Option<SettingsSection> {
        let paths = Self::restricted_without_note(sync, cx);
        let rows: Vec<_> = paths
            .into_iter()
            .map(|path| {
                let name = note_name(path.as_str()).to_owned();
                let id = format!("members.open-{path}");
                let open = press(cx, move |this, window, cx| {
                    this.open_versions(path.clone(), window, cx);
                });
                SettingsRow::new(format!("{id}-row"), name).child(button(
                    id,
                    tr!("Remove Restriction…"),
                    false,
                    false,
                    open,
                ))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            SettingsSection::new(tr!("Deleted Notes Still Restricted"))
                .children(rows)
                .footer(tr!(
                    "Their earlier versions stay on the server, and only the people who had \
                     access can read them. A new note with the same name and place is restricted \
                     too."
                ))
        })
    }

    fn invites_section(overview: &VaultOverview, cx: &Context<Self>) -> Option<SettingsSection> {
        let rows = overview.invites.items.iter().map(|invite| {
            let expires = invite
                .expires_at
                .as_ref()
                .and_then(|at| at.parse::<Timestamp>().ok());
            let role = role_name(invite.role);
            let description = match expires {
                Some(at) => tr!("{role} · until {date}", date = time(at)),
                None => role.to_string(),
            };
            let id = invite.id.clone();
            let cancel = press(cx, move |this, _, cx| this.cancel_invite(id.clone(), cx));
            SettingsRow::new(
                format!("members.invite-{}", invite.id),
                invite.email.clone(),
            )
            .icon(IconName::Mail)
            .description(description)
            .child(
                Button::new(
                    SharedString::from(format!("members.cancel-{}", invite.email)),
                    tr!("Cancel"),
                )
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| cancel(window, cx)),
            )
        });
        (!overview.invites.items.is_empty()).then(|| {
            SettingsSection::new(tr!("Waiting for an Answer"))
                .action(pill(overview.invites.items.len().to_string(), cx))
                .children(rows)
        })
    }

    fn member_row(
        &self,
        member: &Member,
        is_own: bool,
        manages: bool,
        cx: &Context<Self>,
    ) -> SettingsRow {
        let name = name_of(member);
        let photo = member.photo.as_ref().and_then(|path| self.photos.get(path));
        let face = face(photo.cloned().flatten(), &name, px(PHOTO_SIZE), cx);
        let name = if is_own {
            tr!("{name} (you)")
        } else {
            name.to_string()
        };
        let role = div()
            .debug_selector(|| format!("members.role-{}", member.email))
            .child(pill(role_name(member.role), cx));
        let row = SettingsRow::new(format!("members.member-{}", member.user_id), name)
            .picture(face)
            .description(member.email.clone())
            .children(
                (!member.has_key).then(|| Label::new(tr!("Waiting for access")).tone(Tone::Muted)),
            )
            .child(role);
        if member.role == Role::Owner || is_own || !manages {
            return row;
        }
        let id = member.user_id.clone();
        row.on_open(press(cx, move |this: &mut Self, window, cx| {
            this.open_person(&id, window, cx);
        }))
    }

    fn members_section(
        &self,
        overview: &VaultOverview,
        own: Option<&str>,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let manages = overview.role.is_manager();
        let search = self.people_search(overview);
        let query = search.map_or_else(String::new, |search| {
            search.read(cx).text(cx).trim().to_lowercase()
        });
        let has = |text: &str| text.to_lowercase().contains(&query);
        let is_found = |member: &&Member| {
            let mut groups = overview.groups.items.iter();
            has(&name_of(member))
                || has(&member.email)
                || groups
                    .any(|group| has(&group.name) && group.member_ids.contains(&member.user_id))
        };
        let found: Vec<_> = overview.members.items.iter().filter(is_found).collect();
        let count = found.len().to_string();
        let nobody = found.is_empty().then(|| {
            SettingsRow::new(
                "members.nobody",
                tr!("Nobody Has This Name, Email or Group"),
            )
        });
        let rows = found.into_iter().map(|member| {
            let is_own = own == Some(member.user_id.as_str());
            self.member_row(member, is_own, manages, cx)
        });
        SettingsSection::new(tr!("People"))
            .action(pill(count, cx))
            .children(rows)
            .children(nobody)
    }

    fn leave_section(
        overview: &VaultOverview,
        own: Option<&str>,
        cx: &Context<Self>,
    ) -> Option<SettingsSection> {
        let mut members = overview.members.items.iter();
        let member = members.find(|member| own == Some(member.user_id.as_str()))?;
        if member.role == Role::Owner {
            return None;
        }
        let member = member.clone();
        let leave = press(cx, move |this: &mut Self, window, cx| {
            this.remove(&member, true, window, cx);
        });
        let row = SettingsRow::new("members.leave-row", tr!("Leave This Vault"))
            .description(tr!(
                "Your copies stay on this computer. To come back you need an invitation."
            ))
            .child(button("members.leave", tr!("Leave…"), false, false, leave));
        Some(SettingsSection::untitled().child(row))
    }

    fn groups_section(overview: &VaultOverview, cx: &Context<Self>) -> SettingsSection {
        let manages = overview.role.is_manager();
        let rows = overview.groups.items.iter().map(|group| {
            let names = group.member_ids.iter().map(|id| name_of_id(overview, id));
            let names: Vec<_> = names.collect();
            let more = names.len().saturating_sub(MOST_MEMBERS);
            let shown = names[..names.len() - more].join(", ");
            let text = match (names.is_empty(), more) {
                (true, _) => tr!("Nobody yet").to_string(),
                (false, 0) => shown,
                (false, more) => tr!("{shown} and {more} more"),
            };
            let count = div()
                .debug_selector(|| format!("members.group-{}", group.name))
                .child(pill(names.len().to_string(), cx));
            let row = SettingsRow::new(format!("members.group-{}", group.id), group.name.clone())
                .icon(IconName::Users)
                .description(text)
                .child(count);
            if !manages {
                return row;
            }
            let id = group.id.clone();
            row.on_open(press(cx, move |this: &mut Self, window, cx| {
                this.open_group(Some(&id), window, cx);
            }))
        });
        let none = overview.groups.items.is_empty().then(|| {
            SettingsRow::new("members.no-groups", tr!("No Groups Yet"))
                .description(tr!("A group gives access to several people at once"))
        });
        match manages {
            true => SettingsSection::untitled(),
            false => SettingsSection::new(tr!("Groups")),
        }
        .children(rows)
        .children(none)
    }

    fn settings_section(&self, overview: &VaultOverview, cx: &Context<Self>) -> SettingsSection {
        let settings = &overview.settings;
        let offers = |has: fn(&Capabilities) -> bool| self.server.as_ref().is_none_or(has);
        let switch = |id: &'static str,
                      label: Text,
                      description: Text,
                      is_on: bool,
                      change: fn(bool) -> SettingsChange| {
            let this = cx.weak_entity();
            let switch =
                Switch::new(id, label, is_on)
                    .hide_label()
                    .on_toggle(move |is_on, _, cx| {
                        this.update(cx, |this, cx| this.change_vault(change(is_on), cx))
                            .ok();
                    });
            SettingsRow::new(format!("{id}-row"), label)
                .description(description)
                .child(div().debug_selector(|| id.to_owned()).child(switch))
        };
        let guests = offers(|server| server.guests).then(|| {
            switch(
                "members.guests",
                tr!("Guests"),
                tr!("People outside the vault can open the notes and folders that you pick"),
                settings.allow_guests,
                |is_on| SettingsChange {
                    allow_guests: Some(is_on),
                    ..SettingsChange::default()
                },
            )
        });
        let links = offers(|server| server.public_links).then(|| {
            switch(
                "members.public-links",
                tr!("Public Links"),
                tr!("Members can publish notes and templates to people outside the vault"),
                settings.allow_public_links,
                |is_on| SettingsChange {
                    allow_public_links: Some(is_on),
                    ..SettingsChange::default()
                },
            )
        });
        let is_same = Some(&self.typed_domains(cx)) == self.known_domains.as_ref();
        let save = press(cx, |this, _, cx| this.save_domains(cx));
        let domains = field(
            "members.domains",
            tr!("Allowed Email Domains"),
            self.domains.clone(),
        )
        .description(tr!(
            "Only people with these addresses can be invited. Empty allows everyone."
        ))
        .child(button(
            "members.save-domains",
            tr!("Save"),
            false,
            is_same,
            save,
        ));
        SettingsSection::new(tr!("Sharing"))
            .children(guests)
            .children(links)
            .child(domains)
    }
}

impl MembersPage {
    fn people_search(&self, overview: &VaultOverview) -> Option<Entity<TextField>> {
        (overview.members.items.len() > MANY_PEOPLE).then(|| self.search.clone())
    }

    /// The parts of the page for those who manage the vault, and what each of them adds.
    fn top(&self, cx: &Context<Self>) -> Div {
        const PARTS: [Part; 3] = [Part::People, Part::Groups, Part::Rules];
        let selected = PARTS.iter().position(|part| *part == self.part);
        let this = cx.weak_entity();
        let choice = SegmentedControl::new(
            "members.part",
            tr!("Part of the Page"),
            [tr!("People"), tr!("Groups"), tr!("Rules")],
            selected.unwrap_or_default(),
        )
        .on_select(move |part, _, cx| {
            this.update(cx, |this, cx| {
                this.part = PARTS[part];
                cx.notify();
            })
            .ok();
        });
        let add = match self.part {
            Part::People => Some(button(
                "members.invite",
                tr!("Invite…"),
                true,
                false,
                press(cx, Self::open_invite),
            )),
            Part::Groups => Some(button(
                "members.new-group",
                tr!("New Group…"),
                true,
                false,
                press(cx, |this: &mut Self, window, cx| {
                    this.open_group(None, window, cx);
                }),
            )),
            Part::Rules => None,
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(rems_from_px(28.))
            .child(
                div()
                    .debug_selector(|| "members.part".to_owned())
                    .child(choice),
            )
            .children(add)
    }
}

impl Render for MembersPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().flex().flex_col().gap(rems_from_px(22.));
        let Some(sync) = self.sync.upgrade() else {
            return page;
        };
        let sync = sync.read(cx);
        let Some(overview) = sync.overview().filter(|_| sync.files().is_some()) else {
            return page
                .child(Self::off_section(sync.is_linked()))
                .children(Self::own_key_section(sync, cx));
        };
        let account = sync
            .account()
            .and_then(|account| account.read(cx).signed_in());
        let own = account.map(|account| account.user_id.as_str());
        let page = page
            .children(Self::key_section(overview, &sync.status().changed_keys, cx))
            .children(self.held_section(cx));
        let problem = self.problem(cx);
        let problem = problem.map(|problem| {
            SettingsSection::untitled().child(buttons("members.problem", Some(&problem), []))
        });
        let own_key = Self::own_key_section(sync, cx).filter(|_| self.is_private());
        if !overview.role.is_manager() {
            let has_groups = !overview.groups.items.is_empty();
            return page
                .children(problem)
                .children(self.people_search(overview))
                .child(self.members_section(overview, own, cx))
                .children(has_groups.then(|| Self::groups_section(overview, cx)))
                .children(own_key)
                .children(self.public_templates.clone())
                .children(Self::leave_section(overview, own, cx));
        }
        let page = page
            .children(Self::comments_section(overview, cx))
            .child(self.top(cx))
            .children(problem);
        match self.part {
            Part::People => page
                .children(self.people_search(overview))
                .children(Self::invites_section(overview, cx))
                .child(self.members_section(overview, own, cx))
                .children(own_key)
                .children(Self::leave_section(overview, own, cx)),
            Part::Groups => page.child(Self::groups_section(overview, cx)),
            Part::Rules => page
                .child(self.settings_section(overview, cx))
                .children(self.public_templates.clone())
                .children(Self::leftover_section(overview, cx))
                .children(Self::deleted_section(sync, cx)),
        }
    }
}
