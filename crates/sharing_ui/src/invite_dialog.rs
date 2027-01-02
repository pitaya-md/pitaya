use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    WeakEntity, Window, div,
};
use language::{Text, tr};
use rustc_hash::FxHashMap;
use sync::{Role, TeamId};
use sync_client::{NewInvite, VaultFiles};
use sync_ui::{
    InviteOutcome, SentInvite, SentInvites, VaultSync,
    dialog::{self, WIDTH, body, footer, header, note, press},
    emails, emails_field,
    form::button,
    read_photo, sharing_problem,
};
use ui::{ControlSize, PopUpButton, SegmentedControl, TextField, TextFieldEvent, rems_from_px};
use uuid::Uuid;
use workspace::OpenVault;

use crate::{
    ROLES, change::Change, guest_places::GuestPlaces, members_page::Server, role_name,
    team_people::TeamPeople,
};

const EDITOR: usize = 1;

/// Invites several people to a vault at once, to all of it or only to some notes.
pub struct InviteDialog {
    sync: WeakEntity<VaultSync>,
    server: Server,
    emails: Entity<TextField>,
    role: usize,
    /// Nothing while the vault or its server takes no guests.
    places: Option<Entity<GuestPlaces>>,
    /// Whether the invitation opens only `places`.
    is_for_places: bool,
    /// The id of the invitation for each email, so that a second try does not invite twice.
    ids: FxHashMap<String, String>,
    team: Option<TeamPeople>,
    /// The emails of the people of the team that the person chose.
    chosen: Vec<String>,
    sent: SentInvites,
    problem: Option<SharedString>,
    change: Entity<Change>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for InviteDialog {}

impl Focusable for InviteDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.emails.focus_handle(cx)
    }
}

/// The word at the end of the text that the person still types, unless it is an email already.
fn unfinished(text: &str) -> &str {
    let mut words = text.rsplit(|letter: char| letter.is_whitespace() || ",;".contains(letter));
    let word = words.next().unwrap_or_default();
    match emails(word) {
        Ok(_) => "",
        Err(_) => word,
    }
}

/// What someone with a role may do.
pub(crate) fn about_role(role: Role) -> Text {
    match role {
        Role::Admin => tr!("Changes notes, invites and removes people, and decides about access."),
        Role::Viewer => tr!("Reads notes and changes none."),
        _ => tr!("Reads and changes notes."),
    }
}

impl InviteDialog {
    pub(crate) fn new(
        sync: &Entity<VaultSync>,
        server: Server,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let emails = emails_field(window, cx);
        let change = cx.new(|_| Change::new(sync.downgrade()));
        let overview = sync.read(cx).overview();
        let takes_guests = overview.is_some_and(|overview| overview.settings.allow_guests);
        let open = sync.read(cx).open_vault();
        let open = open.filter(|_| takes_guests && server.takes_guests);
        let places = open.map(|open: Entity<OpenVault>| {
            cx.new(|cx| GuestPlaces::new(None, open.downgrade(), window, cx))
        });
        let mut subscriptions = vec![
            cx.observe(&change, |_, _, cx| cx.notify()),
            cx.subscribe(&emails, |this, _, event, cx| match event {
                TextFieldEvent::Submitted => this.send(cx),
                TextFieldEvent::Changed => {
                    this.problem = None;
                    cx.notify();
                }
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
        ];
        if let Some(places) = &places {
            subscriptions.push(cx.observe(places, |this, _, cx| {
                this.problem = None;
                cx.notify();
            }));
        }
        if let Some(team) = server.team.clone() {
            Self::ask_team(sync, team, cx);
        }
        Self {
            sync: sync.downgrade(),
            server,
            emails,
            role: EDITOR,
            places,
            is_for_places: false,
            ids: FxHashMap::default(),
            team: None,
            chosen: Vec::new(),
            sent: SentInvites::default(),
            problem: None,
            change,
            _subscriptions: subscriptions,
        }
    }

    fn ask_team(sync: &Entity<VaultSync>, team: TeamId, cx: &mut Context<Self>) {
        let Some(account) = sync.read(cx).account() else {
            return;
        };
        let client = account.read(cx).client().clone();
        let asking = client.clone();
        let people = cx.background_spawn(async move { TeamPeople::read(&asking, &team) });
        cx.spawn(async move |this, cx| {
            let people = match people.await {
                Ok(Some(people)) => people,
                Ok(None) => return,
                Err(error) => {
                    log::warn!("cannot suggest the people of the team: {error}");
                    return;
                }
            };
            let paths = people.photo_paths();
            let shown = this.update(cx, |this, cx| {
                this.team = Some(people);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            for path in paths {
                let (client, asked) = (client.clone(), path.clone());
                let photo = cx.background_spawn(async move { read_photo(&client, &asked) });
                let Some(photo) = photo.await else {
                    continue;
                };
                let kept = this.update(cx, |this, cx| {
                    if let Some(team) = &mut this.team {
                        team.keep_photo(path, photo);
                    }
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Whom to invite: the emails in the field, and the chosen people of the team.
    fn wanted(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let mut wanted = emails(&self.emails.read(cx).text(cx))?;
        if !self.is_for_places {
            let chosen = self.chosen.iter();
            let new: Vec<_> = chosen.filter(|email| !wanted.contains(email)).collect();
            wanted.extend(new.into_iter().cloned());
        }
        Ok(wanted)
    }

    /// Chooses someone of the team. What the person typed to find them has done its work.
    fn toggle(&mut self, email: String, cx: &mut Context<Self>) {
        match self.chosen.iter().position(|chosen| *chosen == email) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(email),
        }
        let text = self.emails.read(cx).text(cx);
        if let Some(rest) = text.strip_suffix(unfinished(&text))
            && rest != text
        {
            self.emails.update(cx, |field, cx| field.set_text(rest, cx));
        }
        self.problem = None;
        cx.notify();
    }

    fn team_part(&self, cx: &Context<Self>) -> Option<Div> {
        let team = self.team.as_ref().filter(|_| !self.is_for_places)?;
        let text = self.emails.read(cx).text(cx);
        let this = cx.weak_entity();
        let toggle = move |email: String, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.toggle(email, cx)).ok();
        };
        let is_free = |email: &str| self.known(email, cx).is_none();
        team.list(unfinished(&text), &self.chosen, is_free, toggle, cx)
    }

    /// What became of the invitations, once they left.
    pub fn sent(&self) -> &SentInvites {
        &self.sent
    }

    /// The places that the invitation opens, when it does not open the whole vault.
    fn chosen_places(&self) -> Option<&Entity<GuestPlaces>> {
        self.places.as_ref().filter(|_| self.is_for_places)
    }

    /// Why someone needs no invitation.
    fn known(&self, email: &str, cx: &App) -> Option<SharedString> {
        let sync = self.sync.upgrade()?;
        let overview = sync.read(cx).overview()?;
        let mut members = overview.members.items.iter();
        let mut invites = overview.invites.items.iter();
        if members.any(|member| member.email.eq_ignore_ascii_case(email)) {
            return Some(tr!("Is in this vault already").into());
        }
        let is_sent = |id: &str| self.ids.get(email).is_some_and(|own| own == id);
        invites
            .any(|invite| invite.email.eq_ignore_ascii_case(email) && !is_sent(&invite.id))
            .then(|| tr!("Has an invitation already").into())
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        match self.wanted(cx) {
            Ok(emails) if emails.is_empty() => {}
            Ok(emails) => self.invite(emails, cx),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn invite(&mut self, emails: Vec<String>, cx: &mut Context<Self>) {
        let can_write = ROLES[self.role] == Role::Editor;
        let places = self.chosen_places();
        let (role, grants) = match places.map(|places| places.read(cx).grants(can_write)) {
            Some(grants) if grants.is_empty() => {
                self.problem = Some(tr!("Choose at least one note or folder").into());
                return;
            }
            Some(grants) => (Role::Guest, grants),
            None => (ROLES[self.role], Vec::new()),
        };
        let mut known = Vec::new();
        let mut added = Vec::new();
        let mut invites = Vec::new();
        for email in emails {
            if let Some(why) = self.known(&email, cx) {
                known.push(SentInvite {
                    email,
                    outcome: InviteOutcome::NotNeeded(why),
                });
                continue;
            }
            let team = self.team.as_ref().filter(|_| role != Role::Guest);
            if let Some((team, member)) = team.and_then(|team| team.may_add(&email)) {
                added.push((team, member, email));
                continue;
            }
            let id = self.ids.entry(email.clone());
            invites.push(NewInvite {
                id: id.or_insert_with(|| Uuid::new_v4().to_string()).clone(),
                email,
                role,
                grants: grants.clone(),
            });
        }
        if invites.is_empty() && added.is_empty() {
            self.problem = Some(match known.as_slice() {
                [_] => tr!("This person is in the vault or has an invitation already").into(),
                _ => tr!("These people are in the vault or have an invitation already").into(),
            });
            return;
        }
        let send = move |files: &VaultFiles| {
            let sent = invites.into_iter().map(|invite| SentInvite {
                outcome: match files.invite(&invite) {
                    Ok(created) => InviteOutcome::Sent(created.link),
                    Err(error) => InviteOutcome::Failed(sharing_problem(&error)),
                },
                email: invite.email,
            });
            let added = added.into_iter().map(|(team, member, email)| {
                let client = files.client();
                let outcome = match client.add_to_team_vault(&team, files.vault(), &member, role) {
                    Ok(()) => InviteOutcome::Added,
                    Err(error) => InviteOutcome::Failed(sharing_problem(&error)),
                };
                SentInvite { email, outcome }
            });
            Ok(added.chain(sent).chain(known).collect::<Vec<_>>())
        };
        let this = cx.weak_entity();
        let keep = move |sent, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.sent.keep(sent);
                cx.notify();
            })
            .ok();
        };
        self.change.update(cx, |change, cx| match role {
            Role::Guest => change.run_after_renames(send, keep, cx),
            _ => change.run(send, keep, cx),
        });
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.invite(self.sent.failed(), cx);
    }

    fn set_for_places(&mut self, is_for_places: bool, cx: &mut Context<Self>) {
        self.is_for_places = is_for_places;
        self.problem = None;
        if is_for_places && ROLES[self.role] == Role::Admin {
            self.role = EDITOR;
        }
        cx.notify();
    }

    /// A guest manages nothing, so they cannot be an admin.
    fn first_role(&self) -> usize {
        usize::from(self.is_for_places)
    }

    fn places_part(&self, cx: &Context<Self>) -> Option<Div> {
        let places = self.places.as_ref()?;
        let this = cx.weak_entity();
        let kind = SegmentedControl::new(
            "invite.kind",
            tr!("What They Can Open"),
            [tr!("Whole Vault"), tr!("Only Some Notes")],
            usize::from(self.is_for_places),
        )
        .size(ControlSize::Small)
        .on_select(move |kind, _, cx| {
            this.update(cx, |this, cx| this.set_for_places(kind == 1, cx))
                .ok();
        });
        let kind = div()
            .debug_selector(|| "invite.kind".to_owned())
            .child(kind);
        let part = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(10.))
            .child(div().flex().child(kind));
        if !self.is_for_places {
            return Some(part);
        }
        let list = GuestPlaces::choices(places, cx);
        let state = places.read(cx);
        let include = (!state.left_out().is_empty()).then(|| {
            let label = match state.left_out().len() {
                1 => tr!("Include It"),
                _ => tr!("Include Them"),
            };
            let include = press(cx, |this: &mut Self, _, cx| {
                if let Some(places) = &this.places {
                    places.update(cx, |places, cx| places.include_left_out(cx));
                }
            });
            div()
                .flex()
                .child(button("invite.include", label, false, false, include))
        });
        let text = note(state.what_guests_see(), cx);
        Some(part.child(list).child(text).children(include))
    }

    fn form(&self, cx: &Context<Self>) -> Div {
        let first = self.first_role();
        let this = cx.weak_entity();
        let role = PopUpButton::new(
            "invite.role",
            tr!("Role"),
            ROLES[first..].iter().map(|role| role_name(*role)),
            self.role - first,
        )
        .on_select(move |role, _, cx| {
            this.update(cx, |this, cx| {
                this.role = role + first;
                cx.notify();
            })
            .ok();
        });
        let field = div()
            .debug_selector(|| "invite.emails".to_owned())
            .flex_1()
            .min_w_0()
            .child(self.emails.clone());
        let line = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(field)
            .child(role);
        let count = self.wanted(cx).map_or(1, |emails| emails.len());
        let label = match count {
            0 | 1 => tr!("Invite").to_string(),
            count => tr!("Invite {count} People"),
        };
        let change = self.change.read(cx);
        let problem = self.problem.as_ref().or(change.problem()).cloned();
        body(WIDTH)
            .child(header(tr!("Invite People"), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(6.))
                    .child(line)
                    .child(note(about_role(ROLES[self.role]), cx)),
            )
            .children(self.team_part(cx))
            .children(self.places_part(cx))
            .children(problem.map(|text| dialog::problem(text, cx)))
            .child(footer(
                None,
                [
                    button(
                        "invite.cancel",
                        tr!("Cancel"),
                        false,
                        false,
                        press(cx, |_, _, cx| cx.emit(DismissEvent)),
                    ),
                    button(
                        "invite.send",
                        label,
                        true,
                        count == 0 || change.is_running(),
                        press(cx, |this, _, cx| this.send(cx)),
                    ),
                ],
            ))
    }

    fn result(&self, cx: &Context<Self>) -> Div {
        let text = match (self.server.sends_email, self.server.is_private) {
            (true, false) => {
                tr!("Each person gets an email. The link does the same and works for 7 days.")
            }
            (true, true) => {
                tr!(
                    "Each person gets an email. This vault is private, and only the link here \
                     has its key, so send each link only to its person. With the email alone \
                     they wait until someone who manages the vault uses Pitaya."
                )
            }
            (false, false) => {
                tr!(
                    "This server sends no email, so send each person their link. It works for 7 \
                     days."
                )
            }
            (false, true) => {
                tr!(
                    "This server sends no email, so send each person their link. It has the key \
                     of the vault, so only they may get it. It works for 7 days."
                )
            }
        };
        let change = self.change.read(cx);
        let again = (!self.sent.failed().is_empty()).then(|| {
            button(
                "invite.again",
                tr!("Try Again"),
                false,
                change.is_running(),
                press(cx, |this, _, cx| this.try_again(cx)),
            )
        });
        let problem = change.problem().cloned();
        body(WIDTH)
            .child(header(self.sent.title(), cx))
            .children(self.sent.has_invitations().then(|| note(text, cx)))
            .child(self.sent.list("invite"))
            .children(problem.map(|text| dialog::problem(text, cx)))
            .child(footer(
                again,
                [button(
                    "invite.done",
                    tr!("Done"),
                    true,
                    false,
                    press(cx, |_, _, cx| cx.emit(DismissEvent)),
                )],
            ))
    }
}

impl Render for InviteDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.sent.is_empty() {
            true => self.form(cx),
            false => self.result(cx),
        }
    }
}
