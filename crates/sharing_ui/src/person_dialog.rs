use gpui::{
    App, AppContext, ClipboardItem, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, Styled, Subscription,
    WeakEntity, Window, div,
};
use language::tr;
use settings_ui::{SettingsRow, SettingsSection};
use sync::{
    Principal, Role, notes_path,
    wire::{Member, VaultOverview},
};
use sync_ui::{
    VaultSync,
    dialog::{self, WIDTH, body, footer, header, note, press, quiet_button},
    form::button,
};
use ui::{ControlSize, IconName, Label, SegmentedControl, rems_from_px};

use crate::{
    MembersPage, ROLES, change::Change, invite_dialog::about_role, name_of, names_of, note_name,
    role_name,
};

/// What one person may do in the vault, for those who manage it.
pub struct PersonDialog {
    page: WeakEntity<MembersPage>,
    sync: WeakEntity<VaultSync>,
    member: Member,
    /// The role that was chosen, before it is saved.
    role: Role,
    /// Whether the key of the vault goes from person to person.
    is_private: bool,
    change: Entity<Change>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for PersonDialog {}

impl Focusable for PersonDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The notes and folders that someone got one by one.
fn places_of(member: &Member, overview: &VaultOverview) -> Vec<String> {
    let own = Principal::User(member.user_id.clone());
    let rules = overview.rules.items.iter();
    let rules = rules.filter(|rule| notes_path(&rule.path).is_none());
    let rules = rules.filter(|rule| rule.entries.iter().any(|entry| entry.principal == own));
    rules
        .map(|rule| note_name(rule.path.trim_end_matches('/')).to_owned())
        .collect()
}

impl PersonDialog {
    pub(crate) fn new(
        page: WeakEntity<MembersPage>,
        sync: &Entity<VaultSync>,
        member: Member,
        is_private: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let change = cx.new(|_| Change::new(sync.downgrade()));
        Self {
            _subscriptions: [
                cx.observe(&change, |_, _, cx| cx.notify()),
                cx.observe(sync, |this, sync, cx| this.follow(&sync, cx)),
            ],
            page,
            sync: sync.downgrade(),
            role: member.role,
            member,
            is_private,
            change,
            focus: cx.focus_handle(),
        }
    }

    /// Closes once the person is no longer in the vault.
    fn follow(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let sync = sync.read(cx);
        let mut members = sync.members().iter();
        let is_there = members.any(|member| member.user_id == self.member.user_id);
        if sync.overview().is_some() && !is_there {
            cx.emit(DismissEvent);
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (member, role) = (self.member.user_id.clone(), self.role);
        let this = cx.weak_entity();
        self.change.update(cx, |change, cx| {
            change.run(
                move |files| files.client().set_role(files.vault(), &member, role),
                move |(), cx| {
                    this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
                },
                cx,
            );
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let member = self.member.clone();
        self.page
            .update(cx, |page, cx| page.remove(&member, false, window, cx))
            .ok();
    }

    fn role_part(&self, cx: &Context<Self>) -> Option<Div> {
        let selected = ROLES.iter().position(|role| *role == self.role)?;
        let this = cx.weak_entity();
        let choice =
            SegmentedControl::new("person.role", tr!("Role"), ROLES.map(role_name), selected)
                .size(ControlSize::Small)
                .on_select(move |role, _, cx| {
                    this.update(cx, |this, cx| {
                        this.role = ROLES[role];
                        cx.notify();
                    })
                    .ok();
                });
        let choice = div()
            .debug_selector(|| "person.role".to_owned())
            .child(choice);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(Label::new(tr!("In This Vault")))
                        .child(choice),
                )
                .child(note(about_role(self.role), cx)),
        )
    }

    fn facts(&self, overview: &VaultOverview) -> Option<SettingsSection> {
        let places = places_of(&self.member, overview);
        let places = (!places.is_empty()).then(|| {
            let label = match self.member.role {
                Role::Guest => tr!("Can Open Only"),
                _ => tr!("Also Has Access To"),
            };
            SettingsRow::new("person.places", label)
                .icon(IconName::Folder)
                .description(names_of(places.iter().map(String::as_str)))
        });
        let groups = overview.groups.items.iter();
        let groups: Vec<_> = groups
            .filter(|group| group.member_ids.contains(&self.member.user_id))
            .map(|group| group.name.as_str())
            .collect();
        let groups = (!groups.is_empty()).then(|| {
            SettingsRow::new("person.groups", tr!("In the Groups"))
                .icon(IconName::Users)
                .description(names_of(groups.iter().copied()))
        });
        let waiting = (!self.member.has_key).then(|| {
            SettingsRow::new("person.waiting", tr!("Waiting for Access"))
                .icon(IconName::Lock)
                .description(tr!(
                    "The vault opens for them once someone who manages it uses Pitaya"
                ))
        });
        let key = self.member.public_key.filter(|_| self.is_private);
        let key = key.map(|key| {
            let key = key.fingerprint().to_string();
            let copied = key.clone();
            SettingsRow::new("person.key", tr!("Security Code"))
                .icon(IconName::Key)
                .description(key)
                .child(quiet_button(
                    "person.copy-key",
                    tr!("Copy"),
                    false,
                    move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    },
                ))
        });
        let rows: Vec<_> = [waiting, places, groups, key]
            .into_iter()
            .flatten()
            .collect();
        (!rows.is_empty()).then(|| SettingsSection::untitled().children(rows))
    }
}

impl Render for PersonDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let change = self.change.read(cx);
        let page = self.page.upgrade();
        let removal = page.and_then(|page| page.read(cx).problem(cx));
        let problem = change.problem().cloned().or(removal);
        let is_running = change.is_running();
        let sync = self.sync.upgrade();
        let facts = sync.and_then(|sync| self.facts(sync.read(cx).overview()?));
        let role = self.role_part(cx);
        let end = match role.is_some() {
            true => vec![
                button(
                    "person.cancel",
                    tr!("Cancel"),
                    false,
                    false,
                    press(cx, |_, _, cx| cx.emit(DismissEvent)),
                ),
                button(
                    "person.save",
                    tr!("Save"),
                    true,
                    is_running || self.role == self.member.role,
                    press(cx, |this, _, cx| this.save(cx)),
                ),
            ],
            false => vec![button(
                "person.done",
                tr!("Done"),
                true,
                false,
                press(cx, |_, _, cx| cx.emit(DismissEvent)),
            )],
        };
        let remove = quiet_button(
            "person.remove",
            tr!("Remove…"),
            is_running,
            press(cx, Self::remove),
        );
        body(WIDTH)
            .track_focus(&self.focus)
            .child(header(name_of(&self.member), cx).detail(self.member.email.clone()))
            .children(role)
            .children(facts)
            .children(problem.map(|text| dialog::problem(text, cx)))
            .child(footer(Some(remove), end))
    }
}
