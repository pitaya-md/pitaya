use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};
use language::tr;
use settings_ui::open_dialog;
use sync::{Role, UserId, VaultId, wire::TeamVault};
use sync_ui::{
    dialog::{self, WIDTH, body, buttons, header, note, press, quiet_button, rows},
    form::{button, face},
};
use ui::{ControlSize, Label, LabelSize, TextField, TextFieldEvent, Tone, rems_from_px};

use crate::{
    OpenTeam,
    access::{AccessRow, Change, Draft, FIRST_ROLE, make_all},
    name_of, named,
    open_team::is_private,
    vault_name,
};

const FACE: f32 = 24.;

/// Who opens a vault of a team, for those who manage the team.
pub struct VaultDialog {
    team: Entity<OpenTeam>,
    vault: TeamVault,
    people: Vec<Person>,
    access: Draft<UserId>,
    search: Entity<TextField>,
    problem: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

struct Person {
    id: UserId,
    name: SharedString,
    email: SharedString,
    photo: Option<String>,
    is_locked: bool,
    /// Whether they are in the vault but do not have its key yet.
    is_waiting: bool,
}

impl EventEmitter<DismissEvent> for VaultDialog {}

impl Focusable for VaultDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl VaultDialog {
    pub(crate) fn open(
        team: &Entity<OpenTeam>,
        vault: &VaultId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let details = team.read(cx).details();
        let mut vaults = details.into_iter().flat_map(|details| &details.vaults);
        let Some(vault) = vaults.find(|known| known.id == *vault).cloned() else {
            return;
        };
        let title = vault_name(&vault.name);
        let dialog = cx.new(|cx| Self::new(team.clone(), vault, window, cx));
        open_dialog(tr!("Who has access to {title}"), dialog, window, cx);
    }

    pub fn new(
        team: Entity<OpenTeam>,
        vault: TeamVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            TextField::search(tr!("Find People"), window, cx)
                .placeholder(tr!("Name or email"))
                .size(ControlSize::Small)
        });
        let members = vault.members.iter().flatten();
        let access = Draft::new(members.map(|member| (member.user_id.clone(), member.role)));
        Self {
            _subscriptions: [
                cx.observe(&team, |_, _, cx| cx.notify()),
                cx.subscribe(&search, |_, _, event, cx| {
                    if matches!(event, TextFieldEvent::Changed) {
                        cx.notify();
                    }
                }),
            ],
            people: Self::people(team.read(cx), &vault),
            team,
            vault,
            access,
            search,
            problem: None,
        }
    }

    /// Everyone in the team, and who is only in the vault.
    fn people(team: &OpenTeam, vault: &TeamVault) -> Vec<Person> {
        let Some(details) = team.details() else {
            return Vec::new();
        };
        let in_vault = vault.members.as_deref().unwrap_or_default();
        let waits = |id: &UserId| {
            let mut members = in_vault.iter();
            members.any(|member| member.user_id == *id && !member.has_key)
        };
        let is_in = |id: &UserId| in_vault.iter().any(|member| member.user_id == *id);
        let person = |id: &UserId, name, email: &str, photo: &Option<String>| Person {
            id: id.clone(),
            name,
            email: email.to_owned().into(),
            photo: photo.clone(),
            is_locked: *id == vault.owner_id || (is_in(id) && !details.may_change(id, team.own())),
            is_waiting: waits(id),
        };
        let members = details.members.iter().map(|member| {
            let name = name_of(member);
            person(&member.user_id, name, &member.email, &member.photo)
        });
        let others = in_vault
            .iter()
            .filter(|member| details.member(&member.user_id).is_none())
            .map(|member| {
                let name = named(&member.display_name, &member.email);
                person(&member.user_id, name, &member.email, &member.photo)
            });
        let mut people: Vec<_> = members.chain(others).collect();
        // Who has access comes first, and stays in place while the person chooses.
        people.sort_by_key(|person| !is_in(&person.id));
        people
    }

    pub fn set(&mut self, person: UserId, role: Option<Role>, cx: &mut Context<Self>) {
        self.access.set(person, role);
        self.problem = None;
        cx.notify();
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    fn found(&self, cx: &App) -> Vec<&Person> {
        let query = self.search.read(cx).text(cx).trim().to_lowercase();
        let people = self.people.iter();
        let is_found = |person: &&Person| {
            person.name.to_lowercase().contains(&query)
                || person.email.to_lowercase().contains(&query)
        };
        people.filter(is_found).collect()
    }

    fn choose_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<_> = self
            .found(cx)
            .iter()
            .map(|person| person.id.clone())
            .collect();
        for id in ids {
            if self.access.role(&id).is_none() {
                self.set(id, Some(FIRST_ROLE), cx);
            }
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let changes = self.people.iter().filter_map(|person| {
            Some(Change {
                vault: self.vault.id.clone(),
                person: person.id.clone(),
                step: self.access.step(&person.id)?,
                about: person.name.clone(),
            })
        });
        let changes: Vec<_> = changes.collect();
        let people: Vec<_> = changes.iter().map(|change| change.person.clone()).collect();
        self.problem = None;
        let this = cx.weak_entity();
        self.team.update(cx, |team, cx| {
            team.change(
                move |client, team| make_all(&changes, client, team),
                move |(done, problem), cx| {
                    this.update(cx, |this, cx| {
                        for person in &people[..done] {
                            this.access.is_done(person);
                        }
                        match problem {
                            None => cx.emit(DismissEvent),
                            problem => this.problem = problem,
                        }
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    fn row(&self, person: &Person, cx: &Context<Self>) -> AccessRow {
        let team = self.team.read(cx);
        let picture = team.picture(person.photo.as_ref());
        let picture = face(picture, &person.name, px(FACE), cx);
        let name = match person.id == *team.own() {
            true => tr!("{name} (you)", name = person.name),
            false => person.name.to_string(),
        };
        let detail = match person.is_waiting && self.access.is_saved(&person.id) {
            true => tr!("Waiting for the key").into(),
            false => person.email.clone(),
        };
        let (this, id) = (cx.weak_entity(), person.id.clone());
        AccessRow::new(
            format!("access.{}", person.email),
            name,
            picture,
            self.access.role(&person.id),
            move |role, _, cx| {
                this.update(cx, |this, cx| this.set(id.clone(), role, cx))
                    .ok();
            },
        )
        .detail(Some(detail))
        .locked(person.is_locked)
    }
}

impl Render for VaultDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = self.team.read(cx).is_running();
        let found = self.found(cx);
        let can_choose = found
            .iter()
            .any(|person| self.access.role(&person.id).is_none());
        let list = match found.is_empty() {
            true => div()
                .py(rems_from_px(12.))
                .child(Label::new(tr!("Nobody has this name or email")).tone(Tone::Muted)),
            false => rows(
                "access.people",
                found
                    .into_iter()
                    .map(|person| self.row(person, cx).into_any_element()),
                cx,
            ),
        };
        let count = self.access.len();
        let count = tr!(
            count,
            one: "{count} person has access",
            other: "{count} people have access"
        );
        let all = quiet_button(
            "access.all",
            tr!("Choose Everyone"),
            !can_choose || is_running,
            press(cx, |this, _, cx| this.choose_all(cx)),
        );
        let is_private = is_private(&self.vault);
        body(WIDTH)
            .child(header(vault_name(&self.vault.name), cx).detail(tr!("Who can open this vault")))
            .child(self.search.clone())
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Label::new(count).size(LabelSize::Small).tone(Tone::Muted))
                    .child(all),
            )
            .children(is_private.then(|| {
                note(
                    tr!(
                        "This vault is private. For the people you add, it opens once someone \
                         who has access uses Pitaya."
                    ),
                    cx,
                )
            }))
            .children(self.problem.clone().map(|text| dialog::problem(text, cx)))
            .child(buttons([
                button(
                    "access.cancel",
                    tr!("Cancel"),
                    false,
                    false,
                    press(cx, |_, _, cx| cx.emit(DismissEvent)),
                ),
                button(
                    "access.save",
                    tr!("Save"),
                    true,
                    is_running || !self.access.is_changed(),
                    press(cx, |this, _, cx| this.save(cx)),
                ),
            ]))
    }
}
