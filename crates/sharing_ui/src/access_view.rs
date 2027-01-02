use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, px,
};
use language::{Text, tr};
use secrets::Secret;
use settings_ui::{SettingsRow, SettingsSection};
use sync::{
    AccessLevel, PathRule, Principal, Role, SyncPath, UnclearRule, restricted_folder, rule_at,
    wire::VaultOverview,
};
use sync_client::NewInvite;
use sync_ui::{
    VaultSync,
    form::{button, buttons, face},
};
use ui::{
    Icon, IconName, Label, ModalKind, PopUpButton, SegmentedControl, TextField, TextFieldEvent,
    ThemeContext, Toast, ToastKind, Tone, copy_secret, rems_from_px,
};
use uuid::Uuid;
use vault::VaultPath;
use workspace::Workspace;

use crate::{
    PublishView,
    change::Change,
    dialog,
    guest_places::{GuestPlaces, path_of},
    name_of, name_of_id, role_name,
};

const WIDTH: f32 = 560.;
const FACE: f32 = 28.;
const TALLEST: f32 = 800.;
const LEVELS: [AccessLevel; 2] = [AccessLevel::View, AccessLevel::Edit];
const LEVEL_NAMES: [Text; 2] = [tr!("Can View"), tr!("Can Edit")];

/// Who may open a note, or a folder with everything in it.
pub struct AccessView {
    sync: WeakEntity<VaultSync>,
    /// A folder ends with `/`.
    path: String,
    change: Entity<Change>,
    guest: Entity<TextField>,
    guest_level: usize,
    guest_places: Entity<GuestPlaces>,
    invited: Option<Invited>,
    /// Puts the note on the web, for one that can go there.
    public: Option<Entity<PublishView>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// The guest who was invited last.
struct Invited {
    email: String,
    places: usize,
    /// Opens the notes at once.
    link: Option<Secret>,
}

impl AccessView {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let Some(target) = workspace
            .target(window, cx)
            .filter(|target| !target.is_root())
        else {
            return;
        };
        let open = workspace.vault().clone();
        let sync = VaultSync::of(&open, cx);
        if sync.read(cx).overview().is_none() {
            let toast = Toast::new(ToastKind::Info, tr!("This vault is not shared"))
                .description(tr!("Turn on sync in the settings to share it."));
            workspace.show_toast(toast, cx);
            return;
        }
        let files = open.read(cx).files();
        let is_folder = files.entry(&target).is_some_and(vault::Entry::is_folder);
        let public = target
            .is_markdown()
            .then(|| PublishView::part(&open, target.clone(), cx));
        let view = cx.new(|cx| Self {
            public,
            ..Self::new(&sync, &target, is_folder, window, cx)
        });
        workspace.open_modal(ModalKind::Dialog, tr!("Manage access"), view, window, cx);
    }

    pub fn new(
        sync: &Entity<VaultSync>,
        target: &VaultPath,
        is_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let change = cx.new(|_| Change::new(sync.downgrade()));
        let guest = cx.new(|cx| {
            TextField::new(tr!("Email of a Guest"), window, cx).placeholder("name@example.com")
        });
        let path = path_of(target, is_folder);
        let vault = sync.read(cx).open_vault();
        let vault = vault.map_or_else(WeakEntity::new_invalid, |vault| vault.downgrade());
        let guest_places = cx.new(|cx| GuestPlaces::new(Some(path.clone()), vault, window, cx));
        Self {
            _subscriptions: vec![
                cx.observe(&guest_places, |_, _, cx| cx.notify()),
                cx.observe(sync, |_, _, cx| cx.notify()),
                cx.observe(&change, |_, _, cx| cx.notify()),
                cx.subscribe(&guest, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted => this.invite(cx),
                    _ => cx.notify(),
                }),
            ],
            sync: sync.downgrade(),
            path,
            change,
            guest,
            guest_level: 0,
            guest_places,
            invited: None,
            public: None,
            focus: cx.focus_handle(),
        }
    }

    /// The rule that the server had last.
    fn rule(&self, overview: &VaultOverview) -> Result<PathRule, UnclearRule> {
        rule_at(&overview.rules, &self.path)
    }

    /// Changes the rule as the server has it, and the one of the comments with it.
    fn update(
        &mut self,
        update: impl FnOnce(&mut PathRule) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let path = self.path.clone();
        self.change.update(cx, |change, cx| {
            change.run_after_renames(
                move |files| {
                    files
                        .client()
                        .change_path_rule(files.vault(), &path, update)
                },
                |(), _| {},
                cx,
            );
        });
    }

    /// Whether only the people in the rule have access.
    pub fn restrict(&mut self, is_restricted: bool, cx: &mut Context<Self>) {
        self.update(move |rule| rule.restricted = is_restricted, cx);
    }

    /// Gives someone access, or takes away what the rule gives.
    pub fn set(
        &mut self,
        principal: &Principal,
        level: Option<AccessLevel>,
        cx: &mut Context<Self>,
    ) {
        let principal = principal.clone();
        self.update(move |rule| rule.set(&principal, level), cx);
    }

    /// The link of the invitation that left last. It holds the key of the vault.
    pub fn invite_link(&self) -> Option<&Secret> {
        self.invited.as_ref()?.link.as_ref()
    }

    /// Why the last change did not work.
    pub fn problem<'a>(&self, cx: &'a App) -> Option<&'a SharedString> {
        self.change.read(cx).problem()
    }

    fn guest_email(&self, cx: &App) -> Option<String> {
        let email = self.guest.read(cx).text(cx).trim().to_owned();
        email.contains('@').then_some(email)
    }

    /// Someone who is in the vault already gets access, and everyone else an invitation as a guest.
    fn invite(&mut self, cx: &mut Context<Self>) {
        let Some((email, sync)) = self.guest_email(cx).zip(self.sync.upgrade()) else {
            return;
        };
        let level = LEVELS[self.guest_level];
        let member = sync.read(cx).members().iter().find_map(|member| {
            let is_same = member.email.eq_ignore_ascii_case(&email);
            is_same.then(|| Principal::User(member.user_id.clone()))
        });
        if let Some(member) = member {
            return self.open_places(member, level, cx);
        }
        let places = self.guest_places.read(cx);
        let count = places.paths().len();
        let invite = NewInvite {
            id: Uuid::new_v4().to_string(),
            email: email.clone(),
            role: Role::Guest,
            grants: places.grants(level == AccessLevel::Edit),
        };
        self.invited = None;
        let this = cx.weak_entity();
        self.change.update(cx, |change, cx| {
            change.run_after_renames(
                move |files| files.invite(&invite),
                move |created, cx| {
                    this.update(cx, |this, cx| {
                        this.invited = Some(Invited {
                            email,
                            places: count,
                            link: created.link,
                        });
                        this.clear_guest(cx);
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    /// Each place leaves the list once it is open, so that after a problem the rest can be tried
    /// again.
    fn open_places(&mut self, member: Principal, level: AccessLevel, cx: &mut Context<Self>) {
        let places = self.guest_places.read(cx).paths();
        let (opened, mut are_open) = mpsc::unbounded();
        let this = cx.weak_entity();
        self.change.update(cx, |change, cx| {
            change.run_after_renames(
                move |files| {
                    places.into_iter().try_for_each(|path| {
                        let open = |rule: &mut PathRule| rule.open_to(&member, level);
                        files
                            .client()
                            .change_path_rule(files.vault(), &path, open)?;
                        opened.unbounded_send(path).ok();
                        Ok(())
                    })
                },
                move |(), cx| {
                    this.update(cx, |this, cx| this.clear_guest(cx)).ok();
                },
                cx,
            );
        });
        self.guest_places.update(cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                while let Some(path) = are_open.next().await {
                    this.update(cx, |this, cx| this.remove(&path, cx)).ok();
                }
            })
            .detach();
        });
    }

    fn clear_guest(&mut self, cx: &mut Context<Self>) {
        self.guest.update(cx, |field, cx| field.set_text("", cx));
        self.guest_places.update(cx, |places, cx| places.clear(cx));
        cx.notify();
    }

    fn members_only(&self, overview: &VaultOverview) -> SettingsSection {
        let path: Result<SyncPath, _> = self.path.trim_end_matches('/').parse();
        let level = path.map_or(AccessLevel::None, |path| overview.access.level(&path));
        let text = match level {
            AccessLevel::None => tr!("You cannot open this"),
            AccessLevel::View => tr!("You can read this but not change it"),
            AccessLevel::Edit => tr!("You can change this"),
        };
        SettingsSection::untitled()
            .child(SettingsRow::new("access.own", text))
            .footer(tr!(
                "Only the owner and admins of the vault decide about access."
            ))
    }

    fn unclear() -> SettingsSection {
        SettingsSection::untitled().child(
            SettingsRow::new("access.unclear", tr!("This Access Rule Cannot Be Read")).description(
                tr!(
                    "The server has a rule here that this version of the app does not \
                     understand. It stays as it is."
                ),
            ),
        )
    }

    fn kind_section(
        &self,
        overview: &VaultOverview,
        rule: &PathRule,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let above = restricted_folder(&overview.rules.items, &self.path);
        let everyone = match above {
            Some(_) => tr!("Like the Folder"),
            None => tr!("Everyone in the Vault"),
        };
        let this = cx.weak_entity();
        let kinds = SegmentedControl::new(
            "access.kind",
            tr!("Who has access"),
            [everyone, tr!("Only People Added Here")],
            usize::from(rule.restricted),
        )
        .on_select(move |index, _, cx| {
            this.update(cx, |this, cx| {
                this.restrict(index == 1, cx);
            })
            .ok();
        });
        let row = SettingsRow::new("access.restricted", tr!("Who Has Access")).child(kinds);
        let row = match above.filter(|_| !rule.restricted) {
            Some(above) => row.description(tr!(
                "“{folder}” is only open to the people added there",
                folder = above.path.trim_end_matches('/')
            )),
            None => row,
        };
        SettingsSection::untitled().child(row)
    }

    fn entry_rows(
        overview: &VaultOverview,
        rule: &PathRule,
        cx: &Context<Self>,
    ) -> Vec<SettingsRow> {
        let owner = overview.members.items.iter();
        let owner = owner.filter(|member| member.role == Role::Owner);
        let is_owner = |principal: &Principal| {
            let mut owner = owner.clone();
            owner.any(|member| *principal == Principal::User(member.user_id.clone()))
        };
        let entries = rule.entries.iter();
        let entries = entries.filter(|entry| !is_owner(&entry.principal));
        let rows = entries.map(|entry| {
            let (name, kind) = match &entry.principal {
                Principal::User(id) => (name_of_id(overview, id), None),
                Principal::Group(id) => {
                    let group = overview.groups.items.iter().find(|group| group.id == *id);
                    let name = group.map_or(tr!("Unknown group").into(), |group| {
                        SharedString::from(group.name.clone())
                    });
                    (name, Some(tr!("Group")))
                }
            };
            let choices = LEVEL_NAMES.into_iter().chain([tr!("Remove")]);
            let selected = usize::from(entry.level == AccessLevel::Edit);
            let (this, principal) = (cx.weak_entity(), entry.principal.clone());
            let level = PopUpButton::new(
                format!("access.level-{name}"),
                tr!("Access"),
                choices,
                selected,
            )
            .on_select(move |index, _, cx| {
                let level = LEVELS.get(index).copied();
                this.update(cx, |this, cx| this.set(&principal, level, cx))
                    .ok();
            });
            let row = SettingsRow::new(format!("access.entry-{name}"), name.clone()).child(level);
            match kind {
                Some(kind) => row
                    .picture(Icon::new(IconName::Users).color(cx.theme().colors.text_secondary))
                    .description(kind),
                None => row.picture(face(None, &name, px(FACE), cx)),
            }
        });
        let owner = owner.clone().map(|member| {
            let name = name_of(member);
            SettingsRow::new("access.owner", name.clone())
                .picture(face(None, &name, px(FACE), cx))
                .child(Label::new(role_name(member.role)).tone(Tone::Secondary))
        });
        owner.chain(rows).collect()
    }

    /// Everyone who is not in the rule yet and does not have access anyway.
    fn others(overview: &VaultOverview, rule: &PathRule) -> Vec<(SharedString, Principal)> {
        let groups = overview.groups.items.iter().map(|group| {
            let name = SharedString::from(tr!("{name} (group)", name = group.name));
            (name, Principal::Group(group.id.clone()))
        });
        let members = overview.members.items.iter();
        let members = members
            .filter(|member| !member.role.is_manager())
            .map(|member| (name_of(member), Principal::User(member.user_id.clone())));
        let is_new = |principal: &Principal| {
            let mut entries = rule.entries.iter();
            !entries.any(|entry| entry.principal == *principal)
        };
        groups
            .chain(members)
            .filter(|(_, principal)| is_new(principal))
            .collect()
    }

    fn people_section(
        &self,
        overview: &VaultOverview,
        rule: &PathRule,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let others = Self::others(overview, rule);
        let add = (!others.is_empty()).then(|| {
            let names = others.iter().map(|(name, _)| name.clone());
            let choices: Vec<_> = [SharedString::from(tr!("Choose…"))]
                .into_iter()
                .chain(names)
                .collect();
            let this = cx.weak_entity();
            let add = PopUpButton::new("access.add", tr!("Add a person or a group"), choices, 0)
                .on_select(move |index, _, cx| {
                    let chosen = index.checked_sub(1).and_then(|index| others.get(index));
                    if let Some((_, principal)) = chosen {
                        this.update(cx, |this, cx| {
                            this.set(principal, Some(AccessLevel::View), cx);
                        })
                        .ok();
                    }
                });
            SettingsRow::new("access.add-row", tr!("Add a Member or Group")).child(add)
        });
        let problem = self.problem(cx);
        SettingsSection::new(tr!("People"))
            .children(Self::entry_rows(overview, rule, cx))
            .children(add)
            .children(problem.map(|problem| buttons("access.problem", Some(problem), [])))
            .footer(tr!(
                "The owner and admins always have access. Comments follow the same rule."
            ))
    }

    /// Where someone gets access by email, also who is not in the vault.
    fn invite_line(&self, cx: &Context<Self>) -> Div {
        let this = cx.weak_entity();
        let level = PopUpButton::new(
            "access.guest-level",
            tr!("Access"),
            LEVEL_NAMES,
            self.guest_level,
        )
        .on_select(move |level, _, cx| {
            this.update(cx, |this, cx| {
                this.guest_level = level;
                cx.notify();
            })
            .ok();
        });
        let this = cx.weak_entity();
        let invite = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.invite(cx)).ok();
        };
        let is_blocked = self.change.read(cx).is_running() || self.guest_email(cx).is_none();
        let field = div()
            .debug_selector(|| "access.guest".into())
            .flex_1()
            .min_w(rems_from_px(180.))
            .child(self.guest.clone());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(8.))
            .child(field)
            .child(level)
            .child(button(
                "access.invite",
                tr!("Invite"),
                true,
                is_blocked,
                invite,
            ))
    }

    /// What goes with the invitation, and the one that left last.
    fn guest_section(&self, cx: &Context<Self>) -> Option<SettingsSection> {
        let places = self.guest_places.read(cx);
        let is_inviting =
            !self.guest.read(cx).text(cx).trim().is_empty() || places.paths().len() > 1;
        if !is_inviting && self.invited.is_none() {
            return None;
        }
        let invited = self.invited.as_ref().map(|invited| {
            let copy = invited.link.clone().map(|link| {
                let copy = move |window: &mut Window, cx: &mut App| {
                    copy_secret(link.expose(), window, cx);
                };
                button("access.copy-link", tr!("Copy Link"), false, false, copy)
            });
            let title = match invited.places {
                1 => tr!("{email} has an invitation", email = invited.email),
                places => tr!(
                    "{email} has an invitation to {places} places",
                    email = invited.email
                ),
            };
            SettingsRow::new("access.invited", title)
                .description(tr!("With this link it opens at once. It works for 7 days."))
                .children(copy)
        });
        let more = is_inviting.then(|| GuestPlaces::rows(&self.guest_places, cx));
        Some(
            SettingsSection::untitled()
                .children(invited)
                .children(more.into_iter().flatten())
                .footer(places.what_guests_see()),
        )
    }
}

impl AccessView {
    fn content(&self, cx: &Context<Self>) -> Div {
        let title = match self.path.ends_with('/') {
            true => tr!("Share Folder"),
            false => tr!("Share Note"),
        };
        let name = self.path.trim_end_matches('/');
        let name = name.strip_suffix(".md").unwrap_or(name).to_owned();
        let content = dialog::body(WIDTH).child(dialog::header(title, cx).detail(name));
        let Some(sync) = self.sync.upgrade() else {
            return content;
        };
        let Some(overview) = sync.read(cx).overview() else {
            return content.child(SettingsSection::untitled().child(SettingsRow::new(
                "access.off",
                tr!("This vault is not connected to sync"),
            )));
        };
        let content = if overview.role.is_manager() {
            match self.rule(overview) {
                Ok(rule) => {
                    let has_guests = overview.settings.allow_guests;
                    content
                        .children(has_guests.then(|| self.invite_line(cx)))
                        .children(has_guests.then(|| self.guest_section(cx)).flatten())
                        .child(self.people_section(overview, &rule, cx))
                        .child(self.kind_section(overview, &rule, cx))
                }
                Err(_) => content.child(Self::unclear()),
            }
        } else {
            content.child(self.members_only(overview))
        };
        content.children(self.public.clone())
    }
}

impl EventEmitter<DismissEvent> for AccessView {}

impl Focusable for AccessView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AccessView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("access")
            .track_focus(&self.focus)
            .debug_selector(|| "access".into())
            .max_h(rems_from_px(TALLEST))
            .overflow_y_scroll()
            .child(self.content(cx))
    }
}
