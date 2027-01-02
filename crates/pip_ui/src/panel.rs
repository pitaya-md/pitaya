use std::time::{Duration, Instant};

use agent::Summary;
use agent_ui::{AgentMemory, MemoryPage};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Render,
    ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, px,
};
use language::tr;
use markdown_ui::{LinkTarget, MessageField, MessageFieldEvent, OpenLink, ReadingText};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;
use ui::{Alert, AlertButton, ButtonRole, IconName, PasswordField, TextFieldEvent, show_alert};
use vault::VaultPath;
use workspace::{
    ActiveItem, Followed, NoteView, OpenPanel, OpenVaultEvent, Panel, PanelEvent, PanelKind, Side,
    Workspace,
};

use crate::{
    Chat, Chats, PipAccount,
    motion::{ARRIVAL, next_part, typing},
    note_choice::NoteChoice,
    steps::{Step, steps},
};

/// The conversation with Pip that this window shows.
pub struct PipPanel {
    pub(crate) workspace: WeakEntity<Workspace>,
    pub(crate) account: Entity<PipAccount>,
    pub(crate) memory: Entity<AgentMemory>,
    pub(crate) chats: Entity<Chats>,
    /// Nothing until the first question.
    pub(crate) chat: Option<Entity<Chat>>,
    pub(crate) steps: Vec<Step>,
    /// The text of Pip in a step.
    pub(crate) texts: FxHashMap<usize, Entity<ReadingText>>,
    /// When the steps came that were not there when the conversation opened.
    came: FxHashMap<usize, Instant>,
    /// Shows the rest of an answer part by part.
    typing: Option<Task<()>>,
    /// The steps whose notes show.
    pub(crate) unfolded: FxHashSet<usize>,
    pub(crate) field: Entity<MessageField>,
    /// While the person puts in a key.
    pub(crate) key: Option<Entity<PasswordField>>,
    /// Notes that go with the next question, beside the open one.
    chosen: Vec<VaultPath>,
    pub(crate) open_note: Option<VaultPath>,
    /// The open note that the person does not want to hand over.
    unwanted: Option<VaultPath>,
    pub(crate) scroll: ScrollHandle,
    /// Whether the end stays in view while the conversation grows.
    follows_end: bool,
    /// Where the conversation was scrolled to when it was last drawn.
    scrolled: Pixels,
    pub(crate) focus: FocusHandle,
    follow: Option<Subscription>,
    _subscriptions: [Subscription; 5],
}

impl PipPanel {
    pub const ID: &'static str = "pip";

    pub(crate) fn kind() -> PanelKind {
        let open = |request: OpenPanel, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(Self::ID, "Pip", IconName::Pip, Side::Right, open)
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let account = PipAccount::of_the_app(cx);
        let memory = AgentMemory::of(&request.vault, cx);
        let chats = Chats::of(&request.vault, cx);
        let field = cx.new(|cx| {
            MessageField::new(
                tr!("Message to Pip"),
                tr!("Ask about your notes"),
                "",
                window,
                cx,
            )
        });
        let subscriptions = [
            cx.observe(&account, |this, account, cx| {
                if account.read(cx).is_signed_in() {
                    this.key = None;
                }
                cx.notify();
            }),
            cx.observe(&memory, |_, _, cx| cx.notify()),
            cx.observe(&chats, |_, _, cx| cx.notify()),
            cx.subscribe(&request.vault, |this, _, event, cx| {
                this.follow_chosen(event, cx);
            }),
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                MessageFieldEvent::Submitted => this.send(window, cx),
                MessageFieldEvent::Cancelled => this.stop(cx),
            }),
        ];
        let mut this = Self {
            workspace: request.workspace,
            account,
            memory,
            chats,
            chat: None,
            steps: Vec::new(),
            texts: FxHashMap::default(),
            came: FxHashMap::default(),
            typing: None,
            unfolded: FxHashSet::default(),
            field,
            key: None,
            chosen: Vec::new(),
            open_note: None,
            unwanted: None,
            scroll: ScrollHandle::new(),
            follows_end: true,
            scrolled: px(0.),
            focus: cx.focus_handle(),
            follow: None,
            _subscriptions: subscriptions,
        };
        let id = request.state.as_str().and_then(|id| id.parse().ok());
        let chat = id.and_then(|id| this.chats.update(cx, |chats, cx| chats.open(id, cx)));
        if chat.is_some() {
            this.show(chat, window, cx);
        }
        this
    }

    pub fn chat(&self) -> Option<&Entity<Chat>> {
        self.chat.as_ref()
    }

    /// Whether Pip may work in this vault.
    pub(crate) fn is_let_in(&self, cx: &App) -> bool {
        let memory = self.memory.read(cx);
        memory.is_on() && memory.settings().agents().contains_key(&agent::id())
    }

    /// Asks for a key instead of an account.
    pub(crate) fn begin_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = cx.new(|cx| {
            PasswordField::new(tr!("Anthropic API Key"), window, cx).placeholder("sk-ant-…")
        });
        cx.subscribe(&key, |this, _, event, cx| match event {
            TextFieldEvent::Submitted => this.use_key(cx),
            TextFieldEvent::Changed => cx.notify(),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        })
        .detach();
        window.focus(&key.focus_handle(cx), cx);
        self.account.update(cx, PipAccount::forget_problem);
        self.key = Some(key);
        cx.notify();
    }

    pub(crate) fn leave_key(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        self.account.update(cx, PipAccount::forget_problem);
        cx.notify();
    }

    pub(crate) fn use_key(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &self.key {
            let key = key.read(cx).text();
            self.account.update(cx, |this, cx| this.use_key(&key, cx));
        }
    }

    pub(crate) fn can_ask(&self, cx: &App) -> bool {
        let chat = self.chat.as_ref();
        self.is_let_in(cx)
            && self.account.read(cx).is_signed_in()
            && self.account.read(cx).model().is_some()
            && !chat.is_some_and(|chat| chat.read(cx).is_running())
    }

    pub(crate) fn show(
        &mut self,
        chat: Option<Entity<Chat>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat == chat {
            return;
        }
        self.follow = chat.as_ref().map(|chat| {
            cx.observe_in(chat, window, |this, _, window, cx| {
                this.follow_chat(window, cx);
            })
        });
        self.chat = chat;
        self.texts.clear();
        self.unfolded.clear();
        self.steps.clear();
        self.typing = None;
        self.follow_chat(window, cx);
        self.came.clear();
        self.follows_end = true;
        cx.emit(PanelEvent::StateChanged);
    }

    fn follow_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.steps.len();
        self.steps = self.chat.as_ref().map_or_else(Vec::new, |chat| {
            let chat = chat.read(cx);
            steps(chat.items(), chat.attached(), chat.live())
        });
        let count = self.steps.len();
        self.texts.retain(|place, _| *place < count);
        self.came.retain(|place, _| *place < count);
        let now = cx.background_executor().now();
        self.came.extend((known..count).map(|place| (place, now)));
        for (place, step) in self.steps.iter().enumerate() {
            let Step::Pip(text) = step else {
                self.texts.remove(&place);
                continue;
            };
            let arrives = self.came.contains_key(&place) && !cx.reduce_motion();
            if let Some(shown) = self.texts.get(&place) {
                if !arrives || !text.starts_with(shown.read(cx).text().as_str()) {
                    let text = SharedString::from(text.clone());
                    shown.update(cx, |shown, cx| shown.set_text(text, cx));
                }
                continue;
            }
            let end = if arrives {
                next_part(text, 0)
            } else {
                text.len()
            };
            let text = SharedString::from(text[..end].to_owned());
            let shown = cx.new(|cx| ReadingText::for_interface(text, window, cx));
            let preview = shown.read(cx).preview().clone();
            cx.subscribe_in(&preview, window, |this, _, link, window, cx| {
                this.open_link(link, window, cx);
            })
            .detach();
            self.texts.insert(place, shown);
        }
        self.type_on(cx);
        cx.notify();
    }

    /// Keeps the end in view until the person scrolls up, and again once they are back at the end.
    pub(crate) fn follow_end(&mut self) {
        let scrolled = self.scroll.offset().y;
        if scrolled > self.scrolled {
            self.follows_end = false;
        }
        if self.scroll.max_offset().y + scrolled < px(1.) {
            self.follows_end = true;
        }
        self.scrolled = scrolled;
        if self.follows_end {
            self.scroll.scroll_to_bottom();
        }
    }

    /// The text of a step that does not show to its end yet.
    fn rest(&self, cx: &App) -> Option<(usize, &str, usize)> {
        self.texts.iter().find_map(|(place, shown)| {
            let Some(Step::Pip(text)) = self.steps.get(*place) else {
                return None;
            };
            let shown = shown.read(cx).text().len();
            (shown < text.len()).then_some((*place, text.as_str(), shown))
        })
    }

    pub(crate) fn is_typing(&self, place: usize, cx: &App) -> bool {
        self.rest(cx).is_some_and(|(typing, ..)| typing == place)
    }

    fn type_on(&mut self, cx: &mut Context<Self>) {
        let Some((.., shown)) = self.rest(cx).filter(|_| self.typing.is_none()) else {
            return;
        };
        let mut wait = typing(shown);
        self.typing = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(wait).await;
                let next = this.update(cx, |this, cx| this.type_part(cx));
                let Ok(Some(next)) = next else { return };
                wait = next;
            }
        }));
    }

    /// Returns the time until the next part, unless this was the last one.
    fn type_part(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        if let Some((place, text, shown)) = self.rest(cx) {
            let text = SharedString::from(text[..next_part(text, shown)].to_owned());
            if let Some(shown) = self.texts.get(&place) {
                shown.update(cx, |shown, cx| shown.set_text(text, cx));
            }
            cx.notify();
        }
        let next = self.rest(cx).map(|(.., shown)| typing(shown));
        if next.is_none() {
            self.typing = None;
        }
        next
    }

    /// Whether a step came just now, and not with a conversation that was opened.
    pub(crate) fn just_came(&self, place: usize, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let came = self.came.get(&place);
        came.is_some_and(|came| now.duration_since(*came) < 2 * ARRIVAL)
    }

    /// Links to the web are for the text itself.
    fn open_link(&self, link: &OpenLink, window: &mut Window, cx: &mut Context<Self>) {
        let is_ours = match &link.target {
            LinkTarget::Note { .. } | LinkTarget::Tag(_) => true,
            LinkTarget::Destination(address) => {
                !address.contains(':') && !address.starts_with("//")
            }
            LinkTarget::Footnote { .. } => false,
        };
        if !is_ours {
            return;
        }
        let from = self.open_note.clone().unwrap_or_else(VaultPath::root);
        let (workspace, link) = (self.workspace.clone(), link.clone());
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.open_link(from, link, window, cx);
                })
                .ok();
        });
    }

    pub(crate) fn open_path(&self, path: VaultPath, window: &mut Window, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.open_path(path, None, window, cx);
            })
            .ok();
    }

    pub(crate) fn review(&self, window: &mut Window, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| {
                MemoryPage::open(workspace, window, cx);
            })
            .ok();
    }

    /// The open note, unless this conversation has it already or the person took it away.
    pub(crate) fn offered_note(&self, cx: &App) -> Option<&VaultPath> {
        let note = self.open_note.as_ref()?;
        let chat = self.chat.as_ref();
        let has_it = chat.is_some_and(|chat| chat.read(cx).lent().contains(note));
        (!has_it && self.unwanted.as_ref() != Some(note)).then_some(note)
    }

    /// What Pip can open, with what goes with the next question.
    pub(crate) fn attached(&self, cx: &App) -> Vec<VaultPath> {
        let lent = self.chat.as_ref().map(|chat| chat.read(cx).lent());
        let mut attached = lent.unwrap_or_default();
        attached.extend(self.handed_over(cx));
        attached
    }

    /// What goes with the next question.
    fn handed_over(&self, cx: &App) -> Vec<VaultPath> {
        let offered = self.offered_note(cx);
        let chosen = self.chosen.iter().filter(|note| offered != Some(*note));
        offered.into_iter().chain(chosen).cloned().collect()
    }

    pub(crate) fn choose_notes(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let workspace = self.workspace.clone();
        window.focus(&self.field.focus_handle(cx), cx);
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    NoteChoice::open(this, workspace, window, cx);
                })
                .ok();
        });
    }

    pub(crate) fn attach(&mut self, note: VaultPath, cx: &mut Context<Self>) {
        self.chosen.push(note);
        cx.notify();
    }

    fn follow_chosen(&mut self, event: &OpenVaultEvent, cx: &mut Context<Self>) {
        let before = self.chosen.clone();
        self.chosen
            .retain_mut(|note| match Followed::after(event, note) {
                Followed::Same => true,
                Followed::At(path) => {
                    *note = path;
                    true
                }
                Followed::Gone => false,
            });
        if self.chosen != before {
            cx.notify();
        }
    }

    pub(crate) fn leave_out(&mut self, note: &VaultPath, cx: &mut Context<Self>) {
        if let Some(chat) = &self.chat {
            chat.update(cx, |chat, cx| chat.take_back(note, cx));
        }
        self.chosen.retain(|chosen| chosen != note);
        if self.open_note.as_ref() == Some(note) {
            self.unwanted = Some(note.clone());
        }
        cx.notify();
    }

    pub(crate) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.read(cx).text(cx).trim().to_owned();
        if !text.is_empty() && self.ask(text, window, cx) {
            self.field.update(cx, |field, cx| field.set_text("", cx));
        }
    }

    /// Returns whether Pip works on it now.
    pub fn ask(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_ask(cx) {
            return false;
        }
        if self.chat.is_none() {
            let chat = self.chats.update(cx, Chats::begin);
            self.show(chat, window, cx);
        }
        let Some(chat) = self.chat.clone() else {
            return false;
        };
        let notes = self.handed_over(cx);
        let has_begun = chat.update(cx, |chat, cx| chat.ask(question, notes, cx));
        if has_begun {
            self.chosen.clear();
        }
        self.follows_end = true;
        has_begun
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = &self.chat {
            chat.read(cx).stop();
        }
    }

    pub(crate) fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(None, window, cx);
        self.chosen.clear();
        self.unwanted = None;
        window.focus(&self.field.focus_handle(cx), cx);
    }

    pub(crate) fn open_chat(
        &mut self,
        summary: &Summary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = self
            .chats
            .update(cx, |chats, cx| chats.open(summary.id, cx));
        if chat.is_some() {
            self.show(chat, window, cx);
            self.chosen.clear();
        }
    }

    pub(crate) fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chat.as_ref().map(|chat| chat.read(cx).id()) else {
            return;
        };
        let alert = Alert {
            title: tr!("Delete this conversation?").into(),
            message: tr!("It cannot be restored. Your notes and memories stay.").into(),
            buttons: vec![
                AlertButton {
                    label: tr!("Delete").into(),
                    role: ButtonRole::Destructive,
                },
                AlertButton {
                    label: tr!("Cancel").into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&alert, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(0) {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                this.chats.update(cx, |chats, cx| chats.delete(id, cx));
                let shown = this.chat.as_ref().map(|chat| chat.read(cx).id());
                if shown == Some(id) {
                    this.begin(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn unfold(&mut self, step: usize, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&step) {
            self.unfolded.insert(step);
        }
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for PipPanel {}

impl Focusable for PipPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Panel for PipPanel {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_note = |active: &&ActiveItem| {
            let view = active
                .item
                .as_ref()
                .and_then(|item| item.downcast::<NoteView>());
            view.is_some_and(|view| view.read(cx).preview().is_some())
        };
        let note = active.filter(is_note);
        let note = note.and_then(|active| active.location.path.clone());
        if self.open_note != note {
            self.open_note = note;
            self.unwanted = None;
            cx.notify();
        }
    }

    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.is_let_in(cx) && self.account.read(cx).is_signed_in() {
            true => window.focus(&self.field.focus_handle(cx), cx),
            false => window.focus(&self.focus, cx),
        }
    }

    fn state(&self, cx: &App) -> Value {
        let chat = self.chat.as_ref();
        chat.map_or(Value::Null, |chat| chat.read(cx).id().to_string().into())
    }
}

impl Render for PipPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        self.view(window, cx)
    }
}
