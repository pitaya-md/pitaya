use std::sync::Arc;

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    Image, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity,
    Window, div, px,
};
use language::tr;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    UserId,
    wire::{Member, TemplateShare},
};
use sync_client::{GroupChange, VaultFiles};
use sync_ui::{
    ChoiceRow, VaultSync,
    dialog::{self, WIDTH, body, footer, header, note, press, quiet_button, rows},
    emails,
    form::{button, confirm, face},
};
use ui::{ControlSize, Label, LabelSize, TextField, TextFieldEvent, Tone, rems_from_px};

use crate::{change::Change, name_of, names_of};

/// The server takes no longer names.
const LONGEST_NAME: usize = 64;
const FACE: f32 = 24.;

/// Makes a group, or changes one that exists.
pub struct GroupDialog {
    sync: WeakEntity<VaultSync>,
    id: Option<String>,
    name: Entity<TextField>,
    search: Entity<TextField>,
    members: FxHashSet<UserId>,
    /// The photos of the members by their path on the server.
    photos: FxHashMap<String, Option<Arc<Image>>>,
    change: Entity<Change>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<DismissEvent> for GroupDialog {}

impl Focusable for GroupDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

/// Whether a member is one of those that the text looks for. It can be a list of addresses.
fn is_found(member: &Member, query: &str) -> bool {
    match emails(query) {
        Ok(emails) if emails.len() > 1 => emails.contains(&member.email.to_lowercase()),
        _ => {
            let query = query.trim().to_lowercase();
            name_of(member).to_lowercase().contains(&query)
                || member.email.to_lowercase().contains(&query)
        }
    }
}

impl GroupDialog {
    pub(crate) fn new(
        sync: &Entity<VaultSync>,
        id: Option<&str>,
        photos: FxHashMap<String, Option<Arc<Image>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let overview = sync.read(cx).overview();
        let mut groups = overview
            .into_iter()
            .flat_map(|overview| &overview.groups.items);
        let group = groups.find(|group| Some(group.id.as_str()) == id).cloned();
        let name =
            cx.new(|cx| TextField::new(tr!("Group Name"), window, cx).placeholder(tr!("Name")));
        if let Some(group) = &group {
            name.update(cx, |field, cx| field.set_text(&group.name, cx));
        }
        let search = cx.new(|cx| {
            TextField::search(tr!("Find People"), window, cx)
                .placeholder(tr!("Name, email, or a list of emails"))
                .size(ControlSize::Small)
        });
        let change = cx.new(|_| Change::new(sync.downgrade()));
        Self {
            _subscriptions: [
                cx.subscribe(&name, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted => this.save(cx),
                    _ => cx.notify(),
                }),
                cx.subscribe(&search, |_, _, _, cx| cx.notify()),
                cx.observe(&change, |_, _, cx| cx.notify()),
                cx.observe(sync, |_, _, cx| cx.notify()),
            ],
            sync: sync.downgrade(),
            id: id.map(str::to_owned),
            name,
            search,
            members: group
                .into_iter()
                .flat_map(|group| group.member_ids)
                .collect(),
            photos,
            change,
        }
    }

    fn typed_name(&self, cx: &App) -> Option<String> {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        (1..=LONGEST_NAME)
            .contains(&name.chars().count())
            .then_some(name)
    }

    /// The people of the vault that the search finds.
    fn found(&self, cx: &App) -> Vec<Member> {
        let query = self.search.read(cx).text(cx);
        let sync = self.sync.upgrade();
        let members = sync.as_ref().map(|sync| sync.read(cx).members());
        let members = members.into_iter().flatten();
        members
            .filter(|member| is_found(member, &query))
            .cloned()
            .collect()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.typed_name(cx) else {
            return;
        };
        let mut members: Vec<_> = self.members.iter().cloned().collect();
        members.sort_unstable();
        let id = self.id.clone();
        let save = move |files: &VaultFiles| {
            let (client, vault) = (files.client(), files.vault());
            match id {
                None => client.create_group(vault, &name, &members),
                Some(id) => {
                    let change = GroupChange {
                        name: Some(name),
                        member_ids: Some(members),
                    };
                    client.change_group(vault, &id, &change)
                }
            }
        };
        self.change_and_close(save, cx);
    }

    fn change_and_close<R: Send + 'static>(
        &self,
        change: impl FnOnce(&VaultFiles) -> sync_client::Result<R> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let close = move |_, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        };
        self.change
            .update(cx, |running, cx| running.run(change, close, cx));
    }

    fn toggle(&mut self, id: UserId, cx: &mut Context<Self>) {
        if !self.members.remove(&id) {
            self.members.insert(id);
        }
        cx.notify();
    }

    fn choose_found(&mut self, cx: &mut Context<Self>) {
        let found = self.found(cx).into_iter().map(|member| member.user_id);
        self.members.extend(found);
        self.search.update(cx, |search, cx| search.set_text("", cx));
        cx.notify();
    }

    /// The server gives the templates of a deleted group to everyone, so the question names them.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let (window, this) = (window.window_handle(), cx.weak_entity());
        self.change.update(cx, |change, cx| {
            change.run(
                move |files| files.templates_of_group(&id),
                move |templates, cx| {
                    window
                        .update(cx, |_, window, cx| {
                            this.update(cx, |this, cx| {
                                this.confirm_deletion(&templates, window, cx);
                            })
                            .ok();
                        })
                        .ok();
                },
                cx,
            );
        });
    }

    /// The templates stop being shared before the group goes.
    fn confirm_deletion(
        &mut self,
        templates: &[TemplateShare],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let mut message =
            tr!("Its members stay in the vault, but lose the access that the group gave them.")
                .to_string();
        if !templates.is_empty() {
            let names = names_of(templates.iter().map(|share| share.name.as_str()));
            message.push_str("\n\n");
            message.push_str(&tr!(
                "These templates are only for this group: {names}. They stop being shared first, \
                 because without the group the server would give them to everyone in the vault. \
                 To keep one, cancel and share it with others."
            ));
        }
        let action = match templates.is_empty() {
            true => tr!("Delete"),
            false => tr!("Stop Sharing and Delete"),
        };
        let sync = self.sync.upgrade();
        let overview = sync.as_ref().and_then(|sync| sync.read(cx).overview());
        let mut groups = overview
            .into_iter()
            .flat_map(|overview| &overview.groups.items);
        let name = groups.find(|group| group.id == id);
        let title = match name {
            Some(group) => tr!("Delete the group “{name}”?", name = group.name),
            None => tr!("Delete this group?").to_string(),
        };
        let answer = confirm(title, message, action.as_str(), window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.change_and_close(move |files| files.delete_group(&id), cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn list(&self, found: &[Member], cx: &Context<Self>) -> Div {
        if found.is_empty() {
            return note(tr!("Nobody in this vault has this name or email."), cx);
        }
        let people = found.iter().map(|member| {
            let name = name_of(member);
            let photo = member.photo.as_ref().and_then(|path| self.photos.get(path));
            let id = member.user_id.clone();
            let toggle = press(cx, move |this: &mut Self, _, cx| {
                this.toggle(id.clone(), cx)
            });
            ChoiceRow::new(
                format!("group.member-{}", member.email),
                name.clone(),
                face(photo.cloned().flatten(), &name, px(FACE), cx),
                self.members.contains(&member.user_id),
                toggle,
            )
            .detail(Some(member.email.clone()))
            .into_any_element()
        });
        rows("group.members", people, cx)
    }

    fn count_line(&self, found: &[Member], cx: &Context<Self>) -> Div {
        let count: SharedString = match self.members.len() {
            0 => tr!("Nobody chosen").into(),
            1 => tr!("1 person chosen").into(),
            count => tr!("{count} people chosen").into(),
        };
        let is_searching = !self.search.read(cx).text(cx).trim().is_empty();
        let new = found.iter();
        let new = new.filter(|member| !self.members.contains(&member.user_id));
        let choose = match (new.count(), is_searching) {
            (0 | 1, _) => None,
            (_, false) => Some(tr!("Choose Everyone").to_string()),
            (count, true) => Some(tr!("Choose These {count}")),
        };
        let choose = choose.map(|label| {
            quiet_button(
                "group.choose",
                label,
                false,
                press(cx, |this, _, cx| this.choose_found(cx)),
            )
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(rems_from_px(28.))
            .child(Label::new(count).size(LabelSize::Small).tone(Tone::Muted))
            .children(choose)
    }
}

impl Render for GroupDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, save) = match self.id {
            Some(_) => (tr!("Edit Group"), tr!("Save")),
            None => (tr!("New Group"), tr!("Create Group")),
        };
        let found = self.found(cx);
        let change = self.change.read(cx);
        let is_running = change.is_running();
        let problem = change.problem().cloned();
        let delete = self.id.as_ref().map(|_| {
            quiet_button(
                "group.delete",
                tr!("Delete Group…"),
                is_running,
                press(cx, Self::delete),
            )
        });
        body(WIDTH)
            .child(header(title, cx))
            .child(self.name.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .child(self.search.clone())
                    .child(self.list(&found, cx))
                    .child(self.count_line(&found, cx)),
            )
            .children(problem.map(|text| dialog::problem(text, cx)))
            .child(footer(
                delete,
                [
                    button(
                        "group.cancel",
                        tr!("Cancel"),
                        false,
                        false,
                        press(cx, |_, _, cx| cx.emit(DismissEvent)),
                    ),
                    button(
                        "group.save",
                        save,
                        true,
                        is_running || self.typed_name(cx).is_none(),
                        press(cx, |this, _, cx| this.save(cx)),
                    ),
                ],
            ))
    }
}
