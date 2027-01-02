use std::sync::Arc;

use database_ui::{DatabasePage, ShareableDatabase};
use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Task, Window, div, px,
};
use language::{Text, tr};
use settings_ui::{ChoiceCard, SettingsRow, SettingsSection};
use sync::wire::{TemplateShare, TemplateStatus};
use sync_ui::{
    VaultSync,
    form::{button, confirm},
};
use templates::{Origin, ShareKey, Template};
use templates_ui::TemplatesPage;
use ui::{
    Checkbox, Icon, IconName, Label, LabelSize, ModalKind, PopUpButton, ThemeContext, Toast,
    ToastKind, Tone, rems_from_px,
};
use workspace::{Flushed, Item, Workspace};

use crate::{
    Draft, Reach, TeamTemplates, dialog,
    public_templates_view::{allows_public, copy_link, refusal_of, status_of},
    template_review::TemplateReview,
};

const WIDTH: f32 = 560.;
const UNSEEN_GROUP: Text = tr!("A Group You Do Not See");

/// Shares a template or a database with the team or with everyone, and stops that.
pub struct ShareTemplateView {
    templates: Entity<TeamTemplates>,
    sync: Entity<VaultSync>,
    subject: Subject,
    name: SharedString,
    /// Who the user chose here. Nothing until then.
    chosen: Option<Reach>,
    /// What the user is about to publish.
    review: Option<TemplateReview>,
    /// Whether the last change shared it.
    is_done: bool,
    /// Whether the examples of a database go too, once the user chose.
    has_examples: Option<bool>,
    problem: Option<SharedString>,
    is_running: bool,
    focus: FocusHandle,
    _templates: Subscription,
}

pub enum Subject {
    /// The id of a note template of the vault.
    Note(String),
    Database(ShareableDatabase),
    /// The id of a share that this vault has no copy of.
    Shared(String),
}

impl ShareTemplateView {
    /// Shares the database of the page that shows.
    pub fn open_database(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let item = workspace.pane().read(cx).active_item();
        let page = item.and_then(|item| item.downcast::<DatabasePage>());
        let Some(page) = page.filter(|page| page.read(cx).ready(cx).is_some()) else {
            let toast = Toast::new(ToastKind::Info, tr!("Open the database to share first"));
            return workspace.show_toast(toast, cx);
        };
        if !has_sync(workspace, cx) {
            return;
        }
        let flushed = page.update(cx, |page, cx| page.flush(cx));
        cx.spawn_in(window, async move |workspace, cx| {
            if flushed.await == Flushed::Unsaved {
                return;
            }
            let read = page.read_with(cx, |page, cx| page.database().read(cx).shareable(cx));
            let Some(read) = read else {
                return;
            };
            let database = read.await;
            workspace
                .update_in(cx, |workspace, window, cx| match database {
                    Ok(database) => {
                        let name = database.folder.name().to_owned();
                        Self::show(Subject::Database(database), name, workspace, window, cx);
                    }
                    Err(error) => {
                        workspace.report(tr!("The database cannot be shared").as_str(), &error, cx)
                    }
                })
                .ok();
        })
        .detach();
    }

    /// Shows who gets something that the team shares.
    pub fn open_shared(
        id: &str,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let templates = TeamTemplates::of(workspace.vault(), cx);
        let name = templates
            .read(cx)
            .shared(id)
            .map(|share| share.name.clone());
        if let Some(name) = name {
            Self::show(Subject::Shared(id.to_owned()), name, workspace, window, cx);
        }
    }

    fn show(
        subject: Subject,
        name: String,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let open = workspace.vault().clone();
        let (templates, sync) = (TeamTemplates::of(&open, cx), VaultSync::of(&open, cx));
        let view = cx.new(|cx| Self::new(templates, sync, subject, name, cx));
        workspace.open_modal(ModalKind::Dialog, tr!("Share template"), view, window, cx);
    }

    /// Shares the template that the page of templates shows, with what the user typed last.
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let item = workspace.pane().read(cx).active_item();
        let page = item.and_then(|item| item.downcast::<TemplatesPage>());
        let Some(page) = page.filter(|page| page.read(cx).shown(cx).is_some()) else {
            let toast = Toast::new(ToastKind::Info, tr!("Choose the template to share first"))
                .description(tr!("Open Templates shows all of them."));
            return workspace.show_toast(toast, cx);
        };
        if !has_sync(workspace, cx) {
            return;
        }
        let flushed = page.update(cx, |page, cx| page.flush(cx));
        cx.spawn_in(window, async move |workspace, cx| {
            if flushed.await == Flushed::Unsaved {
                return;
            }
            workspace
                .update_in(cx, |workspace, window, cx| {
                    let Some(template) = page.read(cx).shown(cx) else {
                        return;
                    };
                    let subject = Subject::of(&template);
                    Self::show(subject, template.name, workspace, window, cx);
                })
                .ok();
        })
        .detach();
    }

    pub fn new(
        templates: Entity<TeamTemplates>,
        sync: Entity<VaultSync>,
        subject: Subject,
        name: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        templates.update(cx, TeamTemplates::ask);
        Self {
            _templates: cx.observe(&templates, |_, _, cx| cx.notify()),
            templates,
            sync,
            subject,
            name: name.into(),
            chosen: None,
            review: None,
            is_done: false,
            has_examples: None,
            problem: None,
            is_running: false,
            focus: cx.focus_handle(),
        }
    }

    fn run(
        &mut self,
        shares: bool,
        change: impl FnOnce(
            &mut TeamTemplates,
            &mut Context<TeamTemplates>,
        ) -> Task<Result<(), SharedString>>,
        cx: &mut Context<Self>,
    ) {
        if self.is_running {
            return;
        }
        self.problem = None;
        let changed = self.templates.update(cx, change);
        self.is_running = true;
        cx.spawn(async move |this, cx| {
            let changed = changed.await;
            this.update(cx, |this, cx| {
                this.is_running = false;
                match changed {
                    Ok(()) => {
                        (this.chosen, this.has_examples, this.review) = (None, None, None);
                        this.is_done = shares;
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn choose(&mut self, reach: Reach, cx: &mut Context<Self>) {
        (self.chosen, self.is_done) = (Some(reach), false);
        cx.notify();
    }

    /// Shares with the team. What goes to everyone is shown first.
    fn share(&mut self, reach: Reach, cx: &mut Context<Self>) {
        let group = match reach {
            Reach::Team(group) => group,
            reach => return self.prepare(reach, cx),
        };
        match &self.subject {
            Subject::Note(id) => {
                let id = id.clone();
                self.run(true, |templates, cx| templates.share(&id, group, cx), cx);
            }
            Subject::Database(database) => {
                let key = ShareKey::Database(database.folder.clone());
                let reach = Reach::Team(group);
                match Draft::of_database(database.preset(self.has_examples(&reach, cx))) {
                    Ok(draft) => self.run(
                        true,
                        |templates, cx| templates.share_draft(key, Arc::new(draft), reach, cx),
                        cx,
                    ),
                    Err(problem) => {
                        self.problem = Some(problem);
                        cx.notify();
                    }
                }
            }
            Subject::Shared(_) => {}
        }
    }

    fn prepare(&mut self, reach: Reach, cx: &mut Context<Self>) {
        if self.is_running {
            return;
        }
        let draft = match &self.subject {
            Subject::Note(id) => self.templates.read(cx).draft(id, cx),
            Subject::Database(database) => {
                let preset = database.preset(self.has_examples(&reach, cx));
                cx.background_spawn(async move { Draft::of_database(preset) })
            }
            Subject::Shared(_) => return,
        };
        self.problem = None;
        let publisher = self.publisher(cx);
        let read = cx.background_spawn(async move {
            let draft = draft.await?;
            let content = TemplateReview::read(&draft)?;
            Ok((draft, content))
        });
        self.is_running = true;
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.is_running = false;
                match read {
                    Ok((draft, content)) => {
                        let review = TemplateReview::new(draft, content, reach, publisher);
                        this.review = Some(review);
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Sends exactly what the user saw.
    fn publish(&mut self, cx: &mut Context<Self>) {
        if let (Some(review), Some(key)) = (&self.review, self.subject.key()) {
            let (draft, reach) = (review.draft.clone(), review.reach.clone());
            self.run(
                true,
                |templates, cx| templates.share_draft(key, draft, reach, cx),
                cx,
            );
        }
    }

    /// The name that the server shows with a public template.
    fn publisher(&self, cx: &App) -> SharedString {
        let sync = self.sync.read(cx);
        let account = sync
            .account()
            .and_then(|account| account.read(cx).signed_in());
        let own = account.and_then(|account| {
            let mut members = sync.members().iter();
            members.find(|member| member.user_id == account.user_id)
        });
        match own.map_or("", |member| member.display_name.trim()) {
            "" => tr!("Your account has no name").into(),
            name => name.to_owned().into(),
        }
    }

    /// What the user reads before publishing.
    pub fn review(&self) -> Option<String> {
        self.review.as_ref().map(TemplateReview::text)
    }

    fn stop(&self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            tr!("Stop sharing this template?"),
            tr!("Nobody else can get it any more. Copies that people made and notes from it stay."),
            tr!("Stop Sharing").as_str(),
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update(cx, |this, cx| {
                let shared = match &this.subject {
                    Subject::Shared(id) => Some(id.clone()),
                    Subject::Note(_) | Subject::Database(_) => None,
                };
                if let Some(key) = this.subject.key() {
                    this.run(false, |templates, cx| templates.stop(key, cx), cx);
                } else if let Some(id) = shared {
                    this.run(false, |templates, cx| templates.stop_shared(&id, cx), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn review_buttons(&self, cx: &Context<Self>) -> Div {
        let is_busy = self.is_running;
        let this = cx.weak_entity();
        let back = dialog::quiet_button("review.back", tr!("Back"), is_busy, move |_, cx| {
            this.update(cx, |this, cx| {
                (this.review, this.problem) = (None, None);
                cx.notify();
            })
            .ok();
        });
        let this = cx.weak_entity();
        let label = if is_busy {
            tr!("Publishing…")
        } else {
            tr!("Publish")
        };
        let publish = button("review.publish", label, true, is_busy, move |_, cx| {
            this.update(cx, Self::publish).ok();
        });
        div()
            .flex()
            .justify_end()
            .gap(rems_from_px(8.))
            .child(back)
            .child(publish)
    }

    fn can_stop(&self, share: &TemplateShare, cx: &Context<Self>) -> bool {
        let sync = self.sync.read(cx);
        let is_manager = sync
            .overview()
            .is_some_and(|overview| overview.role.is_manager());
        let account = sync.account().and_then(|account| {
            let account = account.read(cx).signed_in()?;
            Some(account.user_id.clone())
        });
        is_manager || account.is_some() && account == share.owner_id
    }

    fn state(&self, cx: &Context<Self>) -> State {
        let templates = self.templates.read(cx);
        if !templates.is_known() {
            return State::Waiting;
        }
        if !templates.is_offered() {
            return State::NotOffered;
        }
        match &self.subject {
            Subject::Shared(id) => match templates.shared(id) {
                Some(share) => State::OfOthers {
                    can_stop: self.can_stop(share, cx),
                },
                None => State::Gone,
            },
            Subject::Note(_) | Subject::Database(_) => {
                let Some(key) = self.subject.key() else {
                    return State::Gone;
                };
                match templates.share_of(&key) {
                    Some(share) => State::Shared {
                        share: Box::new(share.clone()),
                        problem: templates.problem(&key).cloned(),
                    },
                    None => State::Private,
                }
            }
        }
    }

    /// What the user chose, or else what these readers have now. Notes that the team has do not
    /// go to everyone without a choice.
    fn has_examples(&self, reach: &Reach, cx: &App) -> bool {
        self.has_examples.unwrap_or_else(|| {
            let key = self.subject.key();
            let shared = key.and_then(|key| self.templates.read(cx).share_of(&key));
            shared.is_some_and(|share| {
                share.includes_samples && (share.is_public() || !reach.is_public())
            })
        })
    }

    /// Why nothing of this vault can be published.
    fn obstacle(&self, cx: &App) -> Option<Text> {
        (!allows_public(self.sync.read(cx))).then_some(tr!(
            "The owner or an admin can allow public links in the People settings"
        ))
    }

    /// Lets the user send notes of the database along. Nothing when it has none.
    fn examples(&self, reach: &Reach, cx: &Context<Self>) -> Option<Div> {
        let Subject::Database(database) = &self.subject else {
            return None;
        };
        let names: Vec<_> = database
            .examples()
            .map(|name| format!("“{name}”"))
            .collect();
        let label = match names.len() {
            0 => return None,
            1 => tr!("Include an example note").to_string(),
            count => tr!("Include {count} example notes"),
        };
        let this = cx.weak_entity();
        let choice = Checkbox::new("share.examples", label, self.has_examples(reach, cx))
            .disabled(self.is_running)
            .on_toggle(move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.has_examples = Some(is_on);
                    cx.notify();
                })
                .ok();
            });
        let names = tr!(
            "Copies of {names}, with their properties and text",
            names = names.join(", ")
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(2.))
                .child(choice)
                .child(small_text(names, Tone::Muted, cx).pl(rems_from_px(26.))),
        )
    }

    /// The groups that can get the template. `limit` is the one that the server limits it to now,
    /// which stays a choice when this account does not see it.
    fn groups(
        &self,
        reach: &Reach,
        limit: Option<(String, Option<String>)>,
        cx: &App,
    ) -> Vec<(String, SharedString)> {
        let overview = self.sync.read(cx).overview();
        let mut groups: Vec<_> = overview
            .into_iter()
            .flat_map(|overview| &overview.groups.items)
            .map(|group| (group.id.clone(), SharedString::from(group.name.clone())))
            .collect();
        let chosen = group_of(reach).map(|id| (id.to_owned(), None));
        for (id, name) in limit.into_iter().chain(chosen) {
            if !groups.iter().any(|(known, _)| *known == id) {
                let name = name.map_or(UNSEEN_GROUP.into(), SharedString::from);
                groups.push((id, name));
            }
        }
        groups
    }

    /// Who can get the template, each answer with what it means.
    fn audience(
        &self,
        reach: &Reach,
        groups: &[(String, SharedString)],
        cx: &Context<Self>,
    ) -> Div {
        let team = match group_of(reach) {
            Some(_) => reach.clone(),
            None => Reach::Team(None),
        };
        let team_title = match groups.is_empty() {
            true => tr!("Everyone in This Vault"),
            false => tr!("This Vault or a Group"),
        };
        let place = match self.subject {
            Subject::Database(_) => tr!("They find it under New Database."),
            Subject::Note(_) | Subject::Shared(_) => {
                tr!("They find it under New Note from Template.")
            }
        };
        let answers = [
            ("share.team", team_title, place, team),
            (
                "share.link",
                tr!("Anyone with the Link"),
                tr!("It is listed nowhere. They look at it and add it to their own vault."),
                Reach::Link,
            ),
            (
                "share.market",
                tr!("Everyone, in the Marketplace"),
                tr!("The server can check it before it shows there."),
                Reach::Market,
            ),
        ];
        let is_busy = self.is_running;
        let cards = answers.map(|(id, title, description, answer)| {
            let is_chosen = std::mem::discriminant(&answer) == std::mem::discriminant(reach);
            let card = ChoiceCard::new(id, title, description, is_chosen);
            if is_busy {
                return card;
            }
            let this = cx.weak_entity();
            card.on_choose(move |_, cx| {
                this.update(cx, |this, cx| this.choose(answer.clone(), cx))
                    .ok();
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(
                Label::new(tr!("Who can use it?"))
                    .size(LabelSize::Small)
                    .weight(FontWeight::MEDIUM)
                    .tone(Tone::Secondary),
            )
            .children(cards)
            .children(self.group_choice(reach, groups, cx))
    }

    fn group_choice(
        &self,
        reach: &Reach,
        groups: &[(String, SharedString)],
        cx: &Context<Self>,
    ) -> Option<Div> {
        if reach.is_public() || groups.is_empty() {
            return None;
        }
        let selected = group_of(reach)
            .and_then(|id| groups.iter().position(|(known, _)| known == id))
            .map_or(0, |place| place + 1);
        let names = groups.iter().map(|(_, name)| name.clone());
        let choices = std::iter::once(tr!("Everyone in This Vault").into()).chain(names);
        let ids: Vec<_> = groups.iter().map(|(id, _)| id.clone()).collect();
        let this = cx.weak_entity();
        let choice = PopUpButton::new("share.audience", tr!("Group"), choices, selected)
            .disabled(self.is_running)
            .on_select(move |index, _, cx| {
                let group = index.checked_sub(1).and_then(|place| ids.get(place));
                let reach = Reach::Team(group.cloned());
                this.update(cx, |this, cx| this.choose(reach, cx)).ok();
            });
        Some(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(8.))
                .pt(rems_from_px(6.))
                .child(Label::new(tr!("Group")))
                .child(choice),
        )
    }

    /// What the user sees once the template is shared.
    fn done(&self, share: &TemplateShare, cx: &Context<Self>) -> Div {
        let sync = self.sync.read(cx);
        let title: SharedString = if share.is_public() {
            match share.status {
                TemplateStatus::Published => tr!("It is published").into(),
                TemplateStatus::PendingReview | TemplateStatus::Rejected => {
                    tr!("It is sent").into()
                }
            }
        } else {
            match &share.group_name {
                Some(group) => tr!("{group} can use it now").into(),
                None => tr!("Everyone in this vault can use it now").into(),
            }
        };
        let text = match (share.is_public(), &self.subject) {
            (true, _) => status_of(share, sync),
            (false, Subject::Database(_)) => tr!("They find it under New Database."),
            (false, _) => tr!("They find it under New Note from Template."),
        };
        let colors = &cx.theme().colors;
        let mark = div()
            .size(rems_from_px(44.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(colors.success.opacity(0.12))
            .child(Icon::new(IconName::Check).color(colors.success_text));
        let message = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(rems_from_px(10.))
            .pt(rems_from_px(14.))
            .pb(rems_from_px(8.))
            .child(mark)
            .child(
                Label::new(title)
                    .size(LabelSize::Large)
                    .weight(FontWeight::SEMIBOLD),
            )
            .child(small_text(text, Tone::Secondary, cx).text_center())
            .children(copy_link(share, sync, false));
        let this = cx.weak_entity();
        let done = button("share.done", tr!("Done"), true, false, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        let note = tr!("You can change or stop this in the same place.");
        div().child(message).child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(8.))
                .pt(rems_from_px(16.))
                .child(small_text(note, Tone::Secondary, cx).flex_1())
                .child(done),
        )
    }
}

fn group_of(reach: &Reach) -> Option<&str> {
    match reach {
        Reach::Team(group) => group.as_deref(),
        Reach::Link | Reach::Market => None,
    }
}

/// Text on as many lines as it needs.
fn small_text(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .min_w_0()
        .text_size(theme.metrics.font_size - px(1.))
        .text_color(tone.color(theme))
        .child(text.into())
}

enum State {
    Waiting,
    NotOffered,
    Private,
    Shared {
        share: Box<TemplateShare>,
        problem: Option<SharedString>,
    },
    OfOthers {
        can_stop: bool,
    },
    Gone,
}

/// Tells the user when the vault has no server to share anything on.
fn has_sync(workspace: &mut Workspace, cx: &mut Context<Workspace>) -> bool {
    let sync = VaultSync::of(workspace.vault(), cx);
    let has_sync = sync.read(cx).overview().is_some();
    if !has_sync {
        let toast = Toast::new(ToastKind::Info, tr!("This vault does not sync"))
            .description(tr!("Turn on sync in the settings to share a template."));
        workspace.show_toast(toast, cx);
    }
    has_sync
}

impl Subject {
    pub fn of(template: &Template) -> Self {
        let shared = template.remote.as_ref();
        match shared.filter(|_| template.source == Some(Origin::Team)) {
            Some(remote) => Self::Shared(remote.id.clone()),
            None => Self::Note(template.id.clone()),
        }
    }

    /// Nothing for a share that this vault has no copy of.
    fn key(&self) -> Option<ShareKey> {
        match self {
            Self::Note(id) => Some(ShareKey::Note(id.clone())),
            Self::Database(database) => Some(ShareKey::Database(database.folder.clone())),
            Self::Shared(_) => None,
        }
    }

    /// Who gets what, and what the server can read.
    fn terms(&self, reach: &Reach) -> Text {
        match reach {
            Reach::Team(_) => {}
            Reach::Link => {
                return tr!(
                    "Everyone who has the link can use it, even without an account, and the \
                     server can read all of it. You see what leaves the vault before it does. \
                     Your later changes stay here until you publish them."
                );
            }
            Reach::Market => {
                return tr!(
                    "Everyone finds it in the Marketplace of this server, even without an \
                     account, and the server can read all of it. You see what leaves the vault \
                     before it does. Your later changes stay here until you publish them."
                );
            }
        }
        match self {
            Self::Database(_) => {
                tr!(
                    "Only the structure goes: the properties, the views, their filters and the \
                     row templates. Your later changes stay here until you share it again. The \
                     server can read the name of the database and whether it has examples, but \
                     not the content."
                )
            }
            Self::Note(_) | Self::Shared(_) => {
                tr!(
                    "Only the template is shared, with your later changes. Notes made from it \
                     stay yours. The server can read the name and the description of the \
                     template, but not its text."
                )
            }
        }
    }
}

impl EventEmitter<DismissEvent> for ShareTemplateView {}

impl Focusable for ShareTemplateView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ShareTemplateView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .id("share-template")
            .track_focus(&self.focus)
            .debug_selector(|| "share-template".into());
        page.child(dialog::body(WIDTH).children(self.parts(cx)))
    }
}

impl ShareTemplateView {
    fn parts(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if let Some(review) = &self.review {
            return vec![
                dialog::header(tr!("Publish “{name}”?", name = self.name), cx).into_any_element(),
                review.view(self.problem.clone(), cx),
                self.review_buttons(cx).into_any_element(),
            ];
        }
        let title = match self.subject {
            Subject::Database(_) => tr!("Share “{name}” as a Template", name = self.name),
            Subject::Note(_) | Subject::Shared(_) => tr!("Share “{name}”", name = self.name),
        };
        let state = self.state(cx);
        let status = |text: Text| {
            let row = SettingsRow::new("share.status", text).problem(self.problem.clone());
            SettingsSection::untitled().child(row).into_any_element()
        };
        let (share, problem) = match &state {
            State::Waiting => {
                return vec![
                    dialog::header(title, cx).into_any_element(),
                    status(tr!("Waiting for the server…")),
                ];
            }
            State::NotOffered => {
                return vec![
                    dialog::header(title, cx).into_any_element(),
                    status(tr!("The server does not offer shared templates")),
                ];
            }
            State::Gone => {
                return vec![
                    dialog::header(title, cx).into_any_element(),
                    status(tr!("Nobody shares this template any more")),
                ];
            }
            State::OfOthers { can_stop } => {
                let text = match can_stop {
                    true => tr!("You can stop sharing it for everyone"),
                    false => tr!("Only its owner and the admins can stop sharing it"),
                };
                let stop = can_stop.then(|| div().flex().child(self.stop_button(cx)));
                return [dialog::header(title, cx).into_any_element(), status(text)]
                    .into_iter()
                    .chain(stop.map(IntoElement::into_any_element))
                    .collect();
            }
            State::Shared { share, problem } => (Some(&**share), problem.clone()),
            State::Private => (None, None),
        };
        if let Some(share) = share.filter(|_| self.is_done && problem.is_none()) {
            return vec![
                dialog::header(tr!("Shared"), cx).into_any_element(),
                self.done(share, cx).into_any_element(),
            ];
        }
        self.form(title, share, problem, cx)
    }

    fn form(
        &self,
        title: String,
        share: Option<&TemplateShare>,
        problem: Option<SharedString>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let there = share.map(Reach::of);
        let reach = self.chosen.clone().or(there.clone());
        let reach = reach.unwrap_or(Reach::Team(None));
        let is_blocked = reach.is_public() && self.obstacle(cx).is_some();
        let is_followed = !matches!(self.subject, Subject::Database(_)) && !reach.is_public();
        let is_offered =
            !is_blocked && (there.as_ref() != Some(&reach) || problem.is_some() || !is_followed);
        let is_leaving = share.is_some_and(|share| !share.is_public()) && reach.is_public();
        let more = match &reach {
            Reach::Team(Some(_)) => Some(tr!(
                "The server keeps it from members outside the group. The key of the vault, which \
                 every member has, opens it."
            )),
            _ if is_leaving => Some(tr!("Your team no longer finds it in its own lists.")),
            _ => None,
        };
        let terms = self.subject.terms(&reach);
        let terms = more.map_or(terms.to_string(), |more| format!("{terms} {more}"));
        let colors = &cx.theme().colors;
        let terms = div()
            .flex()
            .gap(rems_from_px(8.))
            .child(
                div()
                    .flex_none()
                    .pt(rems_from_px(2.))
                    .child(Icon::new(IconName::CircleInfo).color(colors.text_secondary)),
            )
            .child(small_text(terms, Tone::Secondary, cx).flex_1());
        let limited =
            share.and_then(|share| Some((share.group_id.clone()?, share.group_name.clone())));
        let groups = self.groups(&reach, limited, cx);
        let obstacle = self.obstacle(cx).filter(|_| is_blocked).map(Into::into);
        let problem = self.problem.clone().or(problem).or(obstacle);
        let problem = problem.map(|problem| small_text(problem, Tone::Error, cx));
        let shared = share.map(|share| self.shared_row(share, cx));
        let parts = [
            Some(dialog::header(title, cx).into_any_element()),
            shared.map(IntoElement::into_any_element),
            Some(self.audience(&reach, &groups, cx).into_any_element()),
            Some(terms.into_any_element()),
            self.examples(&reach, cx).map(IntoElement::into_any_element),
            problem.map(IntoElement::into_any_element),
            Some(
                self.form_buttons(&reach, &groups, share.is_some(), is_offered, cx)
                    .into_any_element(),
            ),
        ];
        parts.into_iter().flatten().collect()
    }

    /// How it is shared now, with its link.
    fn shared_row(&self, share: &TemplateShare, cx: &App) -> SettingsSection {
        let sync = self.sync.read(cx);
        let text = match (&share.group_name, &self.subject) {
            _ if share.is_public() => tr!("This template is public").into(),
            (Some(group), _) => tr!("{group} can use it"),
            (None, Subject::Database(_)) => tr!("This database is shared").into(),
            (None, _) => tr!("This template is shared").into(),
        };
        let row = SettingsRow::new("share.now", text);
        let row = match share.is_public() {
            true => row
                .description(status_of(share, sync))
                .problem(refusal_of(share))
                .children(copy_link(share, sync, false)),
            false => row,
        };
        SettingsSection::untitled().child(row)
    }

    fn stop_button(&self, cx: &Context<Self>) -> Div {
        let this = cx.weak_entity();
        let is_busy = self.is_running;
        dialog::quiet_button(
            "share.stop",
            tr!("Stop Sharing…"),
            is_busy,
            move |window, cx| {
                this.update(cx, |this, cx| this.stop(window, cx)).ok();
            },
        )
    }

    fn form_buttons(
        &self,
        reach: &Reach,
        groups: &[(String, SharedString)],
        is_shared: bool,
        is_offered: bool,
        cx: &Context<Self>,
    ) -> Div {
        let is_busy = self.is_running;
        let has_changes = self.chosen.is_some() || self.has_examples.is_some();
        let is_public = reach.is_public();
        let label: SharedString = match (is_busy, is_shared && !has_changes) {
            (true, _) if is_public => tr!("Reading…").into(),
            (true, _) => tr!("Sharing…").into(),
            (false, true) if is_public => tr!("Publish New Version…").into(),
            (false, _) if is_public => tr!("Publish…").into(),
            (false, true) => tr!("Share Again").into(),
            (false, false) => {
                let group = group_of(reach);
                let group = groups.iter().find(|(id, _)| Some(id.as_str()) == group);
                group.map_or(tr!("Share").into(), |(_, name)| {
                    tr!("Share with {name}").into()
                })
            }
        };
        let this = cx.weak_entity();
        let share = is_offered.then(|| {
            let (this, reach) = (this.clone(), reach.clone());
            button("share.share", label, true, is_busy, move |_, cx| {
                this.update(cx, |this, cx| this.share(reach.clone(), cx))
                    .ok();
            })
        });
        let cancel = if is_shared && !has_changes {
            tr!("Done")
        } else {
            tr!("Cancel")
        };
        let cancel = dialog::quiet_button("share.done", cancel, false, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        div()
            .flex()
            .flex_wrap()
            .gap(rems_from_px(8.))
            .children(is_shared.then(|| self.stop_button(cx)))
            .child(div().flex_1())
            .child(cancel)
            .children(share)
    }
}
