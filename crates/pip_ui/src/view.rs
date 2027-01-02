use std::sync::{Arc, LazyLock};

use agent_ui::FolderChoice;
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, FontWeight, Image, ImageFormat,
    InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder,
    relative,
};
use jiff::{Timestamp, tz::TimeZone};
use language::{Text, tr};
use memory::{Grant, Reach};
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, IconSize, Label, LabelSize, ListRow,
    MenuItem, Popover, Scrollbar, Spinner, ThemeContext, Tone, readable_on, rems_from_px,
};
use vault::VaultPath;

use crate::{
    AccountState, Payer, PipPanel,
    chat::Problem,
    motion::{arrive, breathing, thinking},
    shown::shown,
    steps::{Step, Work},
};

const KEYS: &str = "https://platform.claude.com/keys/api-keys";
const MOST_LISTED: usize = 30;
const MOST_ASKED: usize = 60;
/// The picture has a light edge, because Pip is as dark as a dark theme.
static PIP: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let picture = include_bytes!("../assets/pip.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, picture.to_vec()))
});
/// A bubble or a field with one line is a capsule.
const BUBBLE_RADIUS: f32 = 18.;

/// What a person can ask of the open note in one click.
const ABOUT_NOTE: [(IconName, Text, Text); 3] = [
    (
        IconName::ListUnordered,
        tr!("Summarize This Note"),
        tr!("Summarize this note."),
    ),
    (
        IconName::Layers,
        tr!("Make Study Cards"),
        tr!("Make study cards from this note, each one a question and its answer."),
    ),
    (
        IconName::CircleCheck,
        tr!("Review the Text"),
        tr!("Review the text of this note and tell me what could be clearer."),
    ),
];

const ABOUT_MEMORIES: (IconName, Text, Text) = (
    IconName::Bulb,
    tr!("What Do You Remember?"),
    tr!("What do you remember about me and my work?"),
);

impl PipPanel {
    pub(crate) fn view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.follow_end();
        let gate = self.gate(cx);
        let has_steps = !self.steps.is_empty();
        let body = div()
            .id("pip-conversation")
            .size_full()
            .px(rems_from_px(16.))
            .py(rems_from_px(12.))
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let (body, footer) = match (has_steps, gate) {
            (true, gate) => {
                let steps = (0..self.steps.len()).map(|place| self.step(place, cx));
                let body = body
                    .children(steps.collect::<Vec<_>>())
                    .children(self.outcome(window, cx));
                let footer = match gate {
                    Some(gate) => div().p(rems_from_px(12.)).child(gate),
                    None => self.composer(cx),
                };
                (body, Some(footer))
            }
            (false, Some(gate)) => (body.justify_center().child(gate), None),
            (false, None) => (
                body.justify_center().child(self.beginning(cx)),
                Some(self.composer(cx)),
            ),
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .child(Scrollbar::new("pip-scrollbar", self.scroll.clone())),
            )
            .children(footer)
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let title = self.chat.as_ref().map(|chat| chat.read(cx).title().clone());
        let title = title.filter(|title| !title.is_empty());
        let title = title.unwrap_or_else(|| tr!("New Conversation").into());
        let this = cx.weak_entity();
        let content = div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(rems_from_px(6.))
            .px(rems_from_px(8.))
            .child(
                div()
                    .min_w_0()
                    .child(Label::new(title.clone()).weight(FontWeight::SEMIBOLD)),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(IconSize::XSmall)
                    .color(cx.theme().colors.text_muted),
            );
        let label = tr!("Conversations, {title}");
        let trigger = Button::content("pip-conversations", label, content).size(ControlSize::Small);
        let conversations = Popover::menu(trigger, move |mut menu, _, cx| {
            let Some(panel) = this.upgrade() else {
                return menu;
            };
            let shown = panel.read(cx).chat.as_ref();
            let shown = shown.map(|chat| chat.read(cx).id());
            let list = panel.read(cx).chats.read(cx).list().to_vec();
            let today = Timestamp::now().to_zoned(TimeZone::system()).date();
            let is_today = |at: Timestamp| at.to_zoned(TimeZone::system()).date() == today;
            let mut heading = None;
            for summary in list.into_iter().take(MOST_LISTED) {
                let new = match is_today(summary.changed) {
                    true => tr!("Today"),
                    false => tr!("Earlier"),
                };
                if heading != Some(new) {
                    menu = menu.heading(new);
                    heading = Some(new);
                }
                let this = this.clone();
                let is_shown = shown == Some(summary.id);
                let title = summary.title.clone();
                let open = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.open_chat(&summary, window, cx))
                        .ok();
                };
                menu = menu.item(MenuItem::new(title, open).checked(is_shown));
            }
            if heading.is_some() {
                menu = menu.separator();
            }
            let (new, delete) = (this.clone(), this.clone());
            menu.item(
                MenuItem::new(tr!("New Conversation"), move |window, cx| {
                    new.update(cx, |this, cx| this.begin(window, cx)).ok();
                })
                .icon(IconName::Plus),
            )
            .item(
                MenuItem::new(tr!("Delete Conversation…"), move |window, cx| {
                    delete.update(cx, |this, cx| this.delete(window, cx)).ok();
                })
                .icon(IconName::Trash)
                .destructive()
                .disabled(shown.is_none()),
            )
        });
        let new = Button::icon_only("pip-new", IconName::PencilLine, tr!("New Conversation"))
            .size(ControlSize::Small)
            .disabled(self.chat.is_none())
            .on_click(cx.listener(|this, _, window, cx| this.begin(window, cx)));
        div()
            .flex()
            .flex_none()
            .items_center()
            .px(rems_from_px(8.))
            .py(rems_from_px(4.))
            .child(div().flex_1().min_w_0().child(conversations))
            .child(new)
    }

    /// What the person has to do before Pip can work.
    fn gate(&self, cx: &Context<Self>) -> Option<Div> {
        let account = self.account.read(cx);
        let block = if !self.is_let_in(cx) {
            let is_on = self.memory.read(cx).is_on();
            let (title, button) = match is_on {
                true => (tr!("Pip is off in this vault"), tr!("Turn On Pip")),
                false => (tr!("AI is off in this vault"), tr!("Turn On AI")),
            };
            let text = tr!(
                "Pip answers questions about your notes. It reads your memories and the notes \
                 that you attach, and changes nothing in a note until you accept it."
            );
            let turn_on =
                Button::new("pip-turn-on", button).on_click(cx.listener(|this, _, _, cx| {
                    this.memory
                        .update(cx, |memory, cx| memory.turn_on_for(agent::id(), cx));
                }));
            block(title, text, cx)
                .children(
                    self.memory
                        .read(cx)
                        .problem()
                        .map(|problem| sentence(problem.clone(), Tone::Error, cx).text_center()),
                )
                .child(named("pip-turn-on", turn_on))
        } else {
            match account.state() {
                AccountState::Unknown => div()
                    .flex()
                    .justify_center()
                    .child(Spinner::new("pip-account", tr!("Looking for your account"))),
                AccountState::SignedIn(_) if account.model().is_some() => return None,
                AccountState::SignedIn(_) => self.without_models(cx),
                AccountState::CheckingKey => self.key_form(cx),
                AccountState::SignedOut if self.key.is_some() => self.key_form(cx),
                AccountState::SignedOut => {
                    let text = tr!(
                        "Pip answers with your ChatGPT plan, or with your own Anthropic API key. \
                         Pitaya charges nothing for it. {who_reads}",
                        who_reads = self.who_reads(cx)
                    );
                    let use_key = Button::new("pip-use-key", tr!("Use an Anthropic API Key"))
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(|this, _, window, cx| this.begin_key(window, cx)));
                    block(tr!("Talk with Pip"), text, cx)
                        .children(account.problem().map(|problem| {
                            sentence(problem.clone(), Tone::Error, cx).text_center()
                        }))
                        .child(named("pip-sign-in", self.sign_in_button(cx)))
                        .child(named("pip-use-key", use_key))
                }
                AccountState::SigningIn { page, .. } => {
                    let page = page.clone();
                    let again = Button::new("pip-open-again", tr!("Open the Page Again"))
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, _, cx| cx.open_url(&page));
                    let account = self.account.clone();
                    let cancel = Button::new("pip-cancel", tr!("Cancel"))
                        .variant(ButtonVariant::Ghost)
                        .on_click(move |_, _, cx| account.read(cx).cancel());
                    let text = tr!(
                        "Sign in to ChatGPT on the page that opened. Pip is ready when you come \
                         back."
                    );
                    block(tr!("Continue in your browser"), text, cx)
                        .child(again)
                        .child(named("pip-cancel", cancel))
                }
                AccountState::Failed(problem) => {
                    let account = self.account.clone();
                    let again = Button::new("pip-try-account", tr!("Try Again"))
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, _, cx| account.update(cx, |this, cx| this.refresh(cx)));
                    block(tr!("Your account cannot be read"), problem.clone(), cx).child(again)
                }
            }
        };
        Some(block)
    }

    fn without_models(&self, cx: &Context<Self>) -> Div {
        let account = self.account.read(cx);
        let Some(problem) = account.problem().filter(|_| !account.is_loading_models()) else {
            return div()
                .flex()
                .justify_center()
                .child(Spinner::new("pip-models", tr!("Looking for the models")));
        };
        let (again, out) = (self.account.clone(), self.account.clone());
        block(tr!("Pip has no model yet"), problem.clone(), cx)
            .child(
                Button::new("pip-try-models", tr!("Try Again"))
                    .on_click(move |_, _, cx| again.update(cx, |this, cx| this.load_models(cx))),
            )
            .child(
                Button::new("pip-sign-out", words(account.payer()).leave)
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, _, cx| out.update(cx, |this, cx| this.sign_out(cx))),
            )
    }

    fn key_form(&self, cx: &Context<Self>) -> Div {
        let account = self.account.read(cx);
        let is_checking = matches!(account.state(), AccountState::CheckingKey);
        let is_empty = self.key.as_ref().is_none_or(|key| key.read(cx).is_empty());
        let get = Button::new("pip-get-key", tr!("Get a Key"))
            .variant(ButtonVariant::Ghost)
            .on_click(|_, _, cx| cx.open_url(KEYS));
        let back = Button::new("pip-leave-key", tr!("Back"))
            .variant(ButtonVariant::Secondary)
            .disabled(is_checking)
            .on_click(cx.listener(|this, _, _, cx| this.leave_key(cx)));
        let done = Button::new(
            "pip-keep-key",
            if is_checking {
                tr!("Checking…")
            } else {
                tr!("Use Key")
            },
        )
        .disabled(is_checking || is_empty)
        .on_click(cx.listener(|this, _, _, cx| this.use_key(cx)));
        let text = tr!(
            "Anthropic charges your account there for what you ask Pip. The key stays in the \
             keychain of this computer, and goes to Anthropic only."
        );
        let field = self.key.clone().map(|key| {
            div()
                .debug_selector(|| "pip-key".to_owned())
                .w_full()
                .child(key)
        });
        block(tr!("Use an Anthropic API key"), text, cx)
            .children(field)
            .children(
                account
                    .problem()
                    .map(|problem| sentence(problem.clone(), Tone::Error, cx).text_center()),
            )
            .child(
                div()
                    .flex()
                    .gap(rems_from_px(6.))
                    .child(named("pip-leave-key", back))
                    .child(named("pip-keep-key", done)),
            )
            .child(named("pip-get-key", get))
    }

    fn sign_in_button(&self, _: &App) -> Button {
        let account = self.account.clone();
        Button::new("pip-sign-in", tr!("Continue with ChatGPT"))
            .on_click(move |_, _, cx| account.update(cx, |this, cx| this.sign_in(cx)))
    }

    /// Who gets what, in the words for the person.
    fn who_reads(&self, cx: &App) -> String {
        let company = self.account.read(cx).company();
        let company = company.unwrap_or(tr!("The company that you choose").as_str());
        let settings = self.memory.read(cx).settings();
        let grant = settings.agents().get(&agent::id());
        let reach = grant.map(Grant::reach).unwrap_or_default();
        match reach {
            Reach::All => tr!(
                "{company} receives your questions, and what Pip reads to answer them: your \
                 memories and any note of this vault."
            ),
            Reach::These(folders) if folders.is_empty() => tr!(
                "{company} receives your questions, and what Pip reads to answer them: your \
                 memories and the notes that you attach. The rest of the vault stays closed."
            ),
            Reach::These(folders) => {
                let folders = folders.iter().map(|folder| format!("“{folder}”"));
                let folders = folders.collect::<Vec<_>>().join(", ");
                tr!(
                    "{company} receives your questions, and what Pip reads to answer them: your \
                     memories, the notes that you attach, and what is in {folders}. The rest of \
                     the vault stays closed."
                )
            }
        }
    }

    /// Before the first question.
    fn beginning(&self, cx: &Context<Self>) -> Div {
        let text = self.who_reads(cx);
        let about_note = ABOUT_NOTE
            .iter()
            .filter(|_| self.offered_note(cx).is_some());
        let asks = about_note
            .chain([&ABOUT_MEMORIES])
            .map(|(icon, label, question)| {
                let ask = cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                    this.ask(question.to_string(), window, cx);
                });
                ListRow::new(label.as_str(), *label)
                    .icon(*icon)
                    .on_click(ask)
            });
        block(tr!("What shall we do?"), text, cx)
            .child(div().pt(rems_from_px(12.)).w_full().children(asks))
            .children(
                self.chats
                    .read(cx)
                    .problem()
                    .map(|problem| sentence(problem.clone(), Tone::Error, cx).text_center()),
            )
    }

    fn step(&self, place: usize, cx: &Context<Self>) -> AnyElement {
        let step = self.step_in_place(place, cx);
        match self.just_came(place, cx) {
            true => arrive(("pip-step", place), step),
            false => step.into_any_element(),
        }
    }

    fn step_in_place(&self, place: usize, cx: &Context<Self>) -> Div {
        match &self.steps[place] {
            Step::Person { text, notes } => {
                let theme = cx.theme();
                let notes = notes.iter().map(|note| self.note_button("asked", note, cx));
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_end()
                    .gap(rems_from_px(4.))
                    .child(
                        div()
                            .max_w(relative(0.88))
                            .px(rems_from_px(14.))
                            .py(rems_from_px(8.))
                            .rounded(rems_from_px(BUBBLE_RADIUS))
                            .bg(theme.colors.accent)
                            .text_size(theme.metrics.font_size)
                            .text_color(readable_on(
                                theme.colors.text_on_accent,
                                theme.colors.accent,
                            ))
                            .child(SharedString::from(text.clone())),
                    )
                    .child(chips().justify_end().children(notes))
            }
            Step::Pip(text) => {
                let is_last = place + 1 == self.steps.len();
                let is_live = is_last && self.is_running(cx) || self.is_typing(place, cx);
                let copied = text.clone();
                let copy = Button::new(("pip-copy", place), tr!("Copy"))
                    .variant(ButtonVariant::Ghost)
                    .size(ControlSize::Mini)
                    .icon(IconName::Copy)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    });
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_start()
                    .gap(rems_from_px(4.))
                    .children(self.texts.get(&place).cloned())
                    .when(!is_live, |answer| answer.child(named("pip-copy", copy)))
            }
            Step::Work(work) => self.work(place, work, cx),
        }
    }

    fn work(&self, place: usize, work: &Work, cx: &Context<Self>) -> Div {
        let is_open = self.unfolded.contains(&place);
        let summary = work.summary();
        let line = match (work.is_running, work.read.is_empty()) {
            (true, _) => {
                let summary = match summary.is_empty() {
                    true => tr!("Working…").to_string(),
                    false => summary,
                };
                let text = small(summary, Tone::Secondary);
                div().child(breathing(("pip-breath", place), text))
            }
            (_, true) => div().child(small(summary, Tone::Muted)),
            (_, false) => div().child(named(
                "pip-work",
                Button::new(("pip-work", place), summary)
                    .variant(ButtonVariant::Ghost)
                    .size(ControlSize::Small)
                    .discloses(is_open)
                    .icon(match is_open {
                        true => IconName::ChevronDown,
                        false => IconName::ChevronRight,
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.unfold(place, cx))),
            )),
        };
        let inbox = self.memory.read(cx).inbox();
        let mut waiting = inbox.suggestions.iter().map(|open| &open.suggestion.path);
        let waits = !work.suggested.is_empty() && waiting.any(|path| work.suggested.contains(path));
        let review = waits.then(|| {
            let names = work.suggested.iter().map(name_of).collect::<Vec<_>>();
            let review = Button::new(("pip-review", place), tr!("Review"))
                .variant(ButtonVariant::Secondary)
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, window, cx| this.review(window, cx)));
            surface(cx)
                .flex()
                .items_center()
                .gap(rems_from_px(8.))
                .child(div().flex_1().min_w_0().child(Label::new(tr!(
                    "Suggested changes in {names}",
                    names = names.join(", ")
                ))))
                .child(named("pip-review", review))
        });
        let notes = work.read.iter().filter(|_| is_open);
        let notes = notes.map(|note| self.note_button("read", note, cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems_from_px(8.))
            .child(line.flex().items_center())
            .children(is_open.then(|| chips().children(notes)))
            .children(review)
    }

    pub(crate) fn is_running(&self, cx: &App) -> bool {
        let chat = self.chat.as_ref();
        chat.is_some_and(|chat| chat.read(cx).is_running())
    }

    /// After the last step: Pip thinks, or something went wrong.
    fn outcome(&self, _: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let chat = self.chat.as_ref()?.read(cx);
        if chat.is_running() {
            let is_waiting = match self.steps.last() {
                Some(Step::Person { .. }) => true,
                Some(Step::Work(work)) => !work.is_running,
                _ => false,
            };
            return is_waiting.then(|| {
                let dots = div().flex().flex_none().child(thinking(cx));
                arrive("pip-thinks", dots)
            });
        }
        if let Some(folder) = chat.asks_for() {
            return Some(arrive("pip-asks", self.request(folder, cx)));
        }
        let go_on = |label: Text, variant: ButtonVariant| {
            let chat = self.chat.clone();
            let button = Button::new("pip-go-on", label)
                .variant(variant)
                .size(ControlSize::Small)
                .disabled(!self.can_ask(cx))
                .on_click(move |_, _, cx| {
                    if let Some(chat) = &chat {
                        chat.update(cx, crate::Chat::go_on);
                    }
                });
            named("pip-go-on", button)
        };
        let (text, tone, buttons) = match chat.problem()? {
            Problem::Paused(text) => (
                text,
                Tone::Secondary,
                vec![go_on(tr!("Continue"), ButtonVariant::Secondary)],
            ),
            Problem::LimitReached(text) => (
                text,
                Tone::Error,
                vec![
                    named(
                        "pip-usage",
                        self.usage_button(tr!("Manage Usage"), cx)
                            .variant(ButtonVariant::Default),
                    ),
                    go_on(tr!("Try Again"), ButtonVariant::Ghost),
                ],
            ),
            Problem::Failed(text) => (
                text,
                Tone::Error,
                vec![go_on(tr!("Try Again"), ButtonVariant::Secondary)],
            ),
        };
        let card = surface(cx)
            .debug_selector(|| "pip-problem".to_owned())
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems_from_px(8.))
            .child(sentence(text.clone(), tone, cx))
            .child(div().flex().gap(rems_from_px(6.)).children(buttons));
        Some(card.into_any_element())
    }

    /// Pip wants to read a folder. The person sees which one in full before they give it.
    fn request(&self, asked: &str, cx: &Context<Self>) -> Div {
        let answer = |folder: Option<VaultPath>| {
            let chat = self.chat.clone();
            move |cx: &mut App| {
                if let Some(chat) = &chat {
                    chat.update(cx, |chat, cx| chat.answer_request(folder.clone(), cx));
                }
            }
        };
        let company = self.account.read(cx).company();
        let company = company.unwrap_or(tr!("the company that runs its model").as_str());
        let folder = self.memory.read(cx).folder_named(asked, cx);
        let (title, text, yes) = match folder {
            Some(folder) => {
                let title = tr!("May I read “{folder}”?", folder = shown(folder.as_str()));
                let text = tr!(
                    "It is closed to me. I would read everything in it, and what I read goes to \
                     {company}."
                );
                let give = answer(Some(folder));
                let yes = Button::new("pip-give", tr!("Only in This Conversation"))
                    .size(ControlSize::Small)
                    .on_click(move |_, _, cx| give(cx));
                (title, text, named("pip-give", yes))
            }
            None => {
                let asked = plain(asked);
                let text = tr!(
                    "I asked for “{asked}”, and it is not clear which folder that is. I would \
                     read everything in the one that you choose, only in this conversation, and \
                     what I read goes to {company}."
                );
                let chat = self.chat.clone();
                let choose = move |folder: &VaultPath, cx: &mut App| {
                    if let Some(chat) = &chat {
                        let folder = Some(folder.clone());
                        chat.update(cx, |chat, cx| chat.answer_request(folder, cx));
                    }
                };
                let trigger = Button::new("pip-choose-folder", tr!("Choose a Folder…"))
                    .size(ControlSize::Small);
                let choice =
                    FolderChoice::new(&self.memory, trigger, tr!("Folder for Pip")).show(choose);
                let choice = div()
                    .debug_selector(|| "pip-choose-folder".to_owned())
                    .child(choice);
                (tr!("Which folder may I read?").to_string(), text, choice)
            }
        };
        let refuse = answer(None);
        let no = Button::new("pip-refuse", tr!("No"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(move |_, _, cx| refuse(cx));
        let theme = cx.theme();
        surface(cx)
            .debug_selector(|| "pip-asks".to_owned())
            .flex()
            .flex_none()
            .gap(rems_from_px(8.))
            .child(
                Icon::new(IconName::Folder)
                    .size(IconSize::Small)
                    .color(theme.colors.text_secondary),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(rems_from_px(8.))
                    .child(sentence(title, Tone::Default, cx).font_weight(FontWeight::SEMIBOLD))
                    .child(sentence(text, Tone::Secondary, cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(rems_from_px(6.))
                            .child(yes)
                            .child(named("pip-refuse", no)),
                    ),
            )
    }

    /// What Pip lost without a word of the person, until their next question.
    fn lost(&self, cx: &App) -> Option<Div> {
        let lost = self.chat.as_ref()?.read(cx).lost();
        let names = lost
            .iter()
            .map(|place| format!("“{}”", shown(place.as_str())));
        let names = names.collect::<Vec<_>>().join(", ");
        (!lost.is_empty()).then(|| {
            div()
                .debug_selector(|| "pip-lost".to_owned())
                .child(sentence(
                    tr!("Pip can no longer open {names}: deleted, or moved by another program."),
                    Tone::Secondary,
                    cx,
                ))
        })
    }

    fn welcome(&self, cx: &App) -> Option<Div> {
        let account = self.account.clone();
        if !account.read(cx).is_new() {
            return None;
        }
        let ok = Button::new("pip-welcome", tr!("Got It"))
            .size(ControlSize::Small)
            .on_click(move |_, _, cx| account.update(cx, |this, cx| this.welcome(cx)));
        let payer = self.account.read(cx).payer();
        let words = words(payer);
        let is_lost = payer.is_some_and(Payer::ends_with_the_app);
        let lost = is_lost.then(|| {
            div()
                .debug_selector(|| "pip-not-kept".to_owned())
                .child(sentence(words.not_kept, Tone::Error, cx))
        });
        Some(
            surface(cx)
                .flex()
                .flex_col()
                .gap(rems_from_px(8.))
                .child(Label::new(words.welcome).weight(FontWeight::SEMIBOLD))
                .child(sentence(words.costs, Tone::Secondary, cx))
                .children(lost)
                .child(
                    div()
                        .flex()
                        .gap(rems_from_px(6.))
                        .child(named("pip-welcome", ok))
                        .child(self.usage_button(tr!("Manage Usage"), cx)),
                ),
        )
    }

    fn composer(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let attached = self.attached(cx);
        let notes = attached.iter().map(|note| self.chip(note, cx));
        let add = Button::icon_only("pip-attach", IconName::Plus, tr!("Attach Notes"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Mini)
            .on_click(cx.listener(|this, _, window, cx| this.choose_notes(window, cx)));
        let is_running = self.is_running(cx);
        let send = if is_running {
            Button::icon_only("pip-stop", IconName::Square, tr!("Stop"))
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else {
            let is_empty = self.field.read(cx).is_empty(cx);
            Button::icon_only("pip-send", IconName::PaperPlane, tr!("Send"))
                .variant(ButtonVariant::Default)
                .disabled(is_empty || !self.can_ask(cx))
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        let button = if is_running { "pip-stop" } else { "pip-send" };
        let field = div()
            .flex()
            .items_end()
            .gap(rems_from_px(6.))
            .child(
                div()
                    .debug_selector(|| "pip-field".into())
                    .flex_1()
                    .min_w_0()
                    .px(rems_from_px(14.))
                    .py(rems_from_px(8.))
                    .rounded(rems_from_px(BUBBLE_RADIUS))
                    .bg(theme.colors.fill_quiet)
                    .child(self.field.clone()),
            )
            .child(named(button, send));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems_from_px(8.))
            .p(rems_from_px(12.))
            .children(self.welcome(cx))
            .children(self.lost(cx))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(rems_from_px(8.))
                    .child(
                        chips()
                            .id("pip-attached")
                            .flex_1()
                            .min_w_0()
                            .max_h(rems_from_px(88.))
                            .overflow_y_scroll()
                            .items_center()
                            .child(named("pip-attach", add))
                            .children(notes),
                    )
                    .child(self.model_menu(cx)),
            )
            .child(field)
            .child(
                div()
                    .flex()
                    .items_center()
                    .pl(rems_from_px(14.))
                    .child(div().flex_1().child(small(
                        words(self.account.read(cx).payer()).using,
                        Tone::Muted,
                    )))
                    .child(
                        self.usage_button(tr!("Manage usage"), cx)
                            .size(ControlSize::Mini),
                    ),
            )
    }

    fn model_menu(&self, cx: &App) -> Popover {
        let model = self.account.read(cx).model();
        let label = model.map_or_else(|| tr!("Model").to_string(), |model| model.name.clone());
        let trigger = Button::new("pip-model", label)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Mini);
        let account = self.account.clone();
        Popover::menu(trigger, move |mut menu, _, cx| {
            let current = account.read(cx).model().map(|model| model.id.clone());
            let models = account.read(cx).models().to_vec();
            for model in models {
                let account = account.clone();
                let is_current = current.as_ref() == Some(&model.id);
                let choose = move |_: &mut Window, cx: &mut App| {
                    account.update(cx, |this, cx| this.choose(model.id.clone(), cx));
                };
                menu = menu.item(MenuItem::new(model.name, choose).checked(is_current));
            }
            let email = match account.read(cx).state() {
                AccountState::SignedIn(Payer::Plan(account)) => account.email.clone(),
                _ => None,
            };
            let leave = words(account.read(cx).payer()).leave;
            let account = account.clone();
            menu = menu.separator();
            if let Some(email) = email {
                menu = menu.heading(email);
            }
            menu.item(MenuItem::new(leave, move |_, cx| {
                account.update(cx, |this, cx| this.sign_out(cx));
            }))
        })
    }

    /// A note that Pip can open now, with the way to take it back.
    fn chip(&self, note: &VaultPath, cx: &Context<Self>) -> Div {
        let taken = note.clone();
        let name = name_of(note);
        let remove = Button::icon_only(
            SharedString::from(format!("leave-out-{note}")),
            IconName::Close,
            tr!("Leave Out {name}"),
        )
        .size(ControlSize::Mini)
        .on_click(cx.listener(move |this, _, _, cx| this.leave_out(&taken, cx)));
        let theme = cx.theme();
        div()
            .debug_selector(|| "pip-note".into())
            .flex()
            .items_center()
            .max_w_full()
            .min_w_0()
            .pl(rems_from_px(8.))
            .rounded(theme.metrics.radius)
            .bg(theme.colors.fill_quiet)
            .when(!note.is_markdown(), |chip| {
                let icon = Icon::new(IconName::Folder).size(IconSize::XSmall);
                chip.gap(rems_from_px(4.))
                    .child(icon.color(theme.colors.text_secondary))
            })
            .child(div().min_w_0().child(small(name, Tone::Default)))
            .child(named("pip-leave-out", remove))
    }

    fn note_button(&self, place: &str, note: &VaultPath, cx: &Context<Self>) -> Button {
        let path = note.clone();
        Button::new(SharedString::from(format!("{place}-{note}")), name_of(note))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Mini)
            .icon(IconName::Note)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_path(path.clone(), window, cx);
            }))
    }

    fn usage_button(&self, label: Text, cx: &App) -> Button {
        let page = words(self.account.read(cx).payer()).usage;
        Button::new("pip-usage", label)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(move |_, _, cx| cx.open_url(page))
    }
}

/// What the panel says about who pays.
struct Words {
    welcome: Text,
    costs: Text,
    not_kept: Text,
    using: Text,
    /// The page with what was used and its limit.
    usage: &'static str,
    leave: Text,
}

const PLAN: Words = Words {
    welcome: tr!("You're using your ChatGPT plan"),
    costs: tr!(
        "What you ask Pip uses your ChatGPT plan. You can see and limit the usage in the \
         settings of ChatGPT."
    ),
    not_kept: tr!(
        "You are signed in until Pitaya closes, because the keychain of this computer did not \
         take the account."
    ),
    using: tr!("Using ChatGPT plan"),
    usage: "https://chatgpt.com/settings/usage",
    leave: tr!("Sign Out of ChatGPT"),
};

const KEY: Words = Words {
    welcome: tr!("You're using your Anthropic API key"),
    costs: tr!(
        "Anthropic charges your account there for what you ask Pip. You can see and limit the \
         usage in Claude Console."
    ),
    not_kept: tr!(
        "The key works until Pitaya closes, because the keychain of this computer did not take \
         it."
    ),
    using: tr!("Using Anthropic API key"),
    usage: "https://platform.claude.com/spending/spend-limits",
    leave: tr!("Remove Anthropic API Key"),
};

fn words(payer: Option<&Payer>) -> &'static Words {
    match payer {
        Some(Payer::Key { .. }) => &KEY,
        Some(Payer::Plan(_)) | None => &PLAN,
    }
}

/// Words of the model in a sentence of the app: short, and without letters that nobody sees.
fn plain(text: &str) -> String {
    let is_shown =
        |letter: &char| letter.is_alphanumeric() || letter.is_ascii_graphic() || *letter == ' ';
    text.chars().filter(is_shown).take(MOST_ASKED).collect()
}

fn name_of(path: &VaultPath) -> String {
    let name = path.name();
    shown(name.strip_suffix(".md").unwrap_or(name))
}

fn named(name: &'static str, button: Button) -> Div {
    div().debug_selector(|| name.to_owned()).child(button)
}

fn chips() -> Div {
    div().flex().flex_wrap().gap(rems_from_px(6.))
}

fn surface(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .p(rems_from_px(12.))
        .rounded(theme.metrics.card_radius)
        .border_1()
        .border_color(theme.colors.border_subtle)
        .bg(theme.colors.surface_raised)
}

fn block(title: Text, text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .gap(rems_from_px(12.))
        .child(
            img(PIP.clone())
                .h(rems_from_px(120.))
                .object_fit(ObjectFit::Contain),
        )
        .child(
            Label::new(title)
                .size(LabelSize::Large)
                .weight(FontWeight::MEDIUM),
        )
        .child(sentence(text, Tone::Secondary, cx).text_center())
}

fn small(text: impl Into<SharedString>, tone: Tone) -> Label {
    Label::new(text).size(LabelSize::Small).tone(tone)
}

/// Text on as many lines as it needs, where a label has only one.
fn sentence(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.metrics.font_size)
        .text_color(tone.color(theme))
        .child(text.into())
}
