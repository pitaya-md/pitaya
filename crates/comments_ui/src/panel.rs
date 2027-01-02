use comments::{Message, Part, Thread};
use gpui::{
    AnyElement, App, AppContext, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledText, Subscription,
    WeakEntity, Window, div, prelude::FluentBuilder,
};
use jiff::{Timestamp, tz::TimeZone};
use language::{Text, short_date, short_date_with_year, tr};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, ControlSize, IconName, Label, LabelSize,
    Scrollbar, ThemeContext, Tone, rems_from_px, show_alert,
};
use workspace::{
    ActiveItem, Commands, NoteView, OpenPanel, Panel, PanelEvent, PanelKind, Side, Workspace,
};

use crate::{
    NoteComments, Target,
    composer::{Composer, ComposerEvent},
};

/// The threads of the open note.
pub struct CommentsPanel {
    vault: Entity<workspace::OpenVault>,
    workspace: WeakEntity<Workspace>,
    note: Option<Entity<NoteComments>>,
    /// What the user writes, also in notes that do not show now.
    writing: Vec<Writing>,
    shows_resolved: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
    follow: Option<Subscription>,
}

struct Writing {
    note: WeakEntity<NoteComments>,
    target: Target,
    composer: Entity<Composer>,
    _events: Subscription,
}

impl CommentsPanel {
    pub const ID: &'static str = "comments";

    pub(crate) fn kind() -> PanelKind {
        let open = |request: OpenPanel, _: &mut Window, cx: &mut App| {
            cx.new(|cx| Self {
                vault: request.vault,
                workspace: request.workspace,
                note: None,
                writing: Vec::new(),
                shows_resolved: false,
                scroll: ScrollHandle::new(),
                focus: cx.focus_handle(),
                follow: None,
            })
        };
        let icon = IconName::ChatQuote;
        PanelKind::new(Self::ID, tr!("Comments"), icon, Side::Right, open)
    }

    pub fn note(&self) -> Option<&Entity<NoteComments>> {
        self.note.as_ref()
    }

    fn composer(&self, target: &Target) -> Option<&Entity<Composer>> {
        let note = self.note.as_ref()?;
        let mut writing = self.writing.iter();
        let found =
            writing.find(|writing| writing.target == *target && writing.note == note.downgrade());
        found.map(|writing| &writing.composer)
    }

    /// Lets the user write, and goes on with what is there already.
    fn write(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer(&target).is_none() {
            self.add_composer(target.clone(), window, cx);
        }
        if let Some(composer) = self.composer(&target) {
            window.focus(&composer.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn add_composer(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.note.clone() else {
            return;
        };
        let (label, placeholder, submit) = match &target {
            Target::Draft => (tr!("New comment"), tr!("Add a comment"), tr!("Comment")),
            Target::Reply(_) => (tr!("Reply"), tr!("Reply"), tr!("Reply")),
            Target::Edit { .. } => (tr!("Edit comment"), tr!("Edit comment"), tr!("Save")),
        };
        let text = match &target {
            Target::Edit { thread, message } => {
                let threads = note.read(cx).threads();
                let thread = threads.into_iter().find(|known| known.id == *thread);
                let message = thread.and_then(|thread| thread.message(message));
                message.map(|message| comments::typed(&message.body))
            }
            Target::Draft | Target::Reply(_) => None,
        };
        let text = text.unwrap_or_default();
        let composer =
            cx.new(|cx| Composer::new(&note, &text, label, placeholder, submit, window, cx));
        let events =
            cx.subscribe_in(
                &composer,
                window,
                |this, composer, event, window, cx| match event {
                    ComposerEvent::Submitted(text) => this.submit(composer, text, window, cx),
                    ComposerEvent::Cancelled => this.close(&composer.clone(), window, cx),
                },
            );
        self.writing.push(Writing {
            note: note.downgrade(),
            target,
            composer,
            _events: events,
        });
    }

    fn submit(
        &mut self,
        composer: &Entity<Composer>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut writing = self.writing.iter();
        let Some(writing) = writing.find(|writing| writing.composer == *composer) else {
            return;
        };
        let target = writing.target.clone();
        let sent = writing
            .note
            .update(cx, |note, cx| note.submit(&target, text, cx));
        let Ok(sent) = sent else {
            return;
        };
        let composer = composer.clone();
        cx.spawn_in(window, async move |this, cx| {
            let sent = sent.await;
            this.update_in(cx, |this, window, cx| match sent {
                Ok(()) => this.close(&composer, window, cx),
                Err(problem) => composer.update(cx, |composer, cx| composer.fail(problem, cx)),
            })
            .ok();
        })
        .detach();
    }

    fn close(&mut self, composer: &Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) {
        let mut writing = self.writing.iter();
        let Some(place) = writing.position(|writing| writing.composer == *composer) else {
            return;
        };
        let closed = self.writing.remove(place);
        if closed.target == Target::Draft {
            closed.note.update(cx, NoteComments::drop_draft).ok();
        }
        if composer.focus_handle(cx).contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Goes to the text of a thread.
    fn reveal(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.note.clone() else {
            return;
        };
        let place = note.read(cx).place(&thread);
        let path = note.read(cx).path(cx);
        if let Some(place) = place {
            self.workspace
                .update(cx, |workspace, cx| {
                    workspace.open_path(path, Some(place), window, cx);
                })
                .ok();
        }
        note.update(cx, |note, cx| note.set_current(Some(thread), cx));
    }

    fn delete(
        &mut self,
        thread: String,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.note.clone() else {
            return;
        };
        let alert = Alert {
            title: tr!("Delete this comment?").into(),
            message: tr!("Its text cannot be restored.").into(),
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
        cx.spawn(async move |_, cx| {
            if answer.await == Some(0) {
                note.update(cx, |note, cx| note.delete(thread, message, cx));
            }
        })
        .detach();
    }

    fn follow_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_draft = |note: &Entity<NoteComments>| note.read(cx).draft().is_some();
        if self.note.as_ref().is_some_and(has_draft) && self.composer(&Target::Draft).is_none() {
            self.add_composer(Target::Draft, window, cx);
        }
        cx.notify();
    }

    fn quote(&self, text: SharedString, cx: &App) -> gpui::Div {
        let colors = &cx.theme().colors;
        div()
            .pl(rems_from_px(8.))
            .border_l_2()
            .border_color(colors.accent)
            .text_color(colors.text_secondary)
            .line_clamp(3)
            .child(text)
    }

    fn draft_card(&self, note: &NoteComments, cx: &App) -> Option<AnyElement> {
        let draft = note.draft()?;
        let composer = self.composer(&Target::Draft)?.clone();
        let quote = if draft.is_empty() {
            tr!("The text is gone").into()
        } else {
            note.text(draft.clone(), cx)
        };
        let card = card("draft".into(), true, cx);
        Some(
            card.child(self.quote(quote, cx))
                .child(composer)
                .into_any_element(),
        )
    }

    fn thread_card(
        &self,
        note: &NoteComments,
        thread: &Thread,
        can_write: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = thread.id.clone();
        let is_resolved = thread.is_resolved();
        let is_current = note.current() == Some(id.as_str());
        let quote = {
            let id = id.clone();
            self.quote(thread.anchor.quote.clone().into(), cx)
                .id("quote")
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.reveal(id.clone(), window, cx);
                }))
        };
        let messages = thread.messages();
        let messages = messages
            .iter()
            .map(|message| self.message(note, thread, message, can_write, cx));
        let button = |name: &'static str, label: Text| {
            Button::new(name, label)
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
        };
        let resolve = {
            let (note, id) = (self.note.clone(), id.clone());
            let label = if is_resolved {
                tr!("Reopen")
            } else {
                tr!("Resolve")
            };
            button("resolve", label).on_click(move |_, _, cx| {
                if let Some(note) = &note {
                    note.update(cx, |note, cx| {
                        note.set_resolved(id.clone(), !is_resolved, cx);
                    });
                }
            })
        };
        let reply = Target::Reply(id.clone());
        let composer = self.composer(&reply).cloned();
        let buttons = (can_write && composer.is_none()).then(|| {
            let answer =
                button("reply", tr!("Reply")).on_click(cx.listener(move |this, _, window, cx| {
                    this.write(reply.clone(), window, cx);
                }));
            let selector = |name: &'static str, button: Button| {
                div().debug_selector(|| name.to_owned()).child(button)
            };
            div()
                .flex()
                .gap(rems_from_px(4.))
                .when(!is_resolved, |row| {
                    row.child(selector("comment-reply", answer))
                })
                .child(selector("comment-resolve", resolve))
        });
        card(id.into(), is_current, cx)
            .child(quote)
            .when(note.place(&thread.id).is_none(), |card| {
                card.child(small(tr!("Original text changed"), Tone::Muted))
            })
            .children(messages)
            .children(composer)
            .children(buttons)
            .into_any_element()
    }

    fn message(
        &self,
        note: &NoteComments,
        thread: &Thread,
        message: &Message,
        can_write: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let target = Target::Edit {
            thread: thread.id.clone(),
            message: message.id.clone(),
        };
        let is_own = note
            .author(cx)
            .is_ok_and(|author| author == message.author_id);
        let actions = (can_write && is_own && !message.is_deleted()).then(|| {
            let (thread, id) = (thread.id.clone(), message.id.clone());
            let edit = target.clone();
            div()
                .flex()
                .child(
                    div().debug_selector(|| "comment-edit".to_owned()).child(
                        Button::icon_only("edit", IconName::Pencil, tr!("Edit Comment"))
                            .size(ControlSize::Mini)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.write(edit.clone(), window, cx);
                            })),
                    ),
                )
                .child(
                    div().debug_selector(|| "comment-delete".to_owned()).child(
                        Button::icon_only("delete", IconName::Trash, tr!("Delete Comment"))
                            .size(ControlSize::Mini)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete(thread.clone(), id.clone(), window, cx);
                            })),
                    ),
                )
        });
        let time = time(message.created_at);
        let time = match message.edited_at.is_some() && !message.is_deleted() {
            true => tr!("{time} · edited"),
            false => time,
        };
        let name = note.name_of(&message.author_id, cx);
        let head = div()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .child(Label::new(name).weight(FontWeight::SEMIBOLD))
            .child(div().flex_1().child(small(time, Tone::Muted)))
            .children(actions);
        let body = if message.is_deleted() {
            small(tr!("Comment deleted"), Tone::Muted).into_any_element()
        } else if let Some(composer) = self.composer(&target) {
            composer.clone().into_any_element()
        } else {
            body(&message.body, cx).into_any_element()
        };
        div()
            .id(SharedString::from(message.id.clone()))
            .flex()
            .flex_col()
            .gap(rems_from_px(2.))
            .child(head)
            .child(body)
            .into_any_element()
    }

    fn threads(&self, note: &NoteComments, cx: &Context<Self>) -> Vec<AnyElement> {
        let author = note.author(cx);
        let can_write = author.is_ok();
        let (resolved, open): (Vec<_>, Vec<_>) = note
            .threads()
            .into_iter()
            .partition(|thread| thread.is_resolved());
        let mut parts: Vec<_> = self.draft_card(note, cx).into_iter().collect();
        if let Some(problem) = note.problem() {
            parts.push(sentence(problem.clone(), Tone::Error, cx).into_any_element());
        } else if parts.is_empty() && open.is_empty() && resolved.is_empty() {
            let text = tr!(
                "No comments yet. Select text in the note to comment on it. The comments stay \
                 out of the Markdown file."
            );
            parts.push(sentence(text, Tone::Muted, cx).into_any_element());
        }
        if let Some(reason) = note.waiting(cx) {
            let text = tr!("Not sent yet, only on this computer: {reason}.");
            parts.push(sentence(text, Tone::Warning, cx).into_any_element());
        }
        match author {
            Err(reason) => parts.push(sentence(reason, Tone::Muted, cx).into_any_element()),
            Ok(_) if note.draft().is_none() => {
                let add = Commands::get(crate::ADD, cx).map(|add| add.action().boxed_clone());
                let add = add.map(|add| {
                    Button::new("add", tr!("Add Comment"))
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Secondary)
                        .action(add)
                });
                parts.extend(add.map(IntoElement::into_any_element));
            }
            Ok(_) => {}
        }
        let card = |thread: &&Thread| self.thread_card(note, thread, can_write, cx);
        parts.extend(open.iter().map(card));
        if !resolved.is_empty() {
            let count = resolved.len();
            let label = match self.shows_resolved {
                true => tr!("Hide Resolved ({count})"),
                false => tr!("Show Resolved ({count})"),
            };
            let toggle = Button::new("resolved", label)
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shows_resolved = !this.shows_resolved;
                    cx.notify();
                }));
            parts.push(
                div()
                    .debug_selector(|| "comments-resolved".to_owned())
                    .child(toggle)
                    .into_any_element(),
            );
        }
        if self.shows_resolved {
            parts.extend(resolved.iter().map(card));
        }
        parts
    }
}

fn card(id: ElementId, is_current: bool, cx: &App) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_none()
        .gap(rems_from_px(8.))
        .p(rems_from_px(10.))
        .rounded(theme.metrics.radius)
        .bg(theme.colors.surface_raised)
        .border_1()
        .border_color(if is_current {
            theme.colors.accent
        } else {
            theme.colors.border_subtle
        })
}

fn small(text: impl Into<SharedString>, tone: Tone) -> Label {
    Label::new(text).size(LabelSize::Small).tone(tone)
}

/// Text on as many lines as it needs, where a label has only one.
fn sentence(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .p(rems_from_px(8.))
        .text_size(theme.metrics.font_size)
        .text_color(tone.color(theme))
        .child(text.into())
}

/// The text of a message with its mentions in color.
fn body(message: &str, cx: &App) -> impl IntoElement + use<> {
    let mut text = String::new();
    let mut mentions = Vec::new();
    for part in comments::parts(message) {
        let start = text.len();
        match part {
            Part::Text(part) => text.push_str(part),
            Part::Mention(name) => {
                text.push('@');
                text.push_str(name);
                mentions.push(start..text.len());
            }
        }
    }
    let mark = HighlightStyle {
        color: Some(cx.theme().colors.accent_text),
        ..HighlightStyle::default()
    };
    let highlights = mentions.into_iter().map(|range| (range, mark));
    div()
        .text_size(cx.theme().metrics.font_size)
        .text_color(cx.theme().colors.text)
        .child(StyledText::new(text).with_highlights(highlights))
}

fn time(milliseconds: i64) -> String {
    let Ok(at) = Timestamp::from_millisecond(milliseconds) else {
        return String::new();
    };
    let zone = TimeZone::system();
    let (at, now) = (at.to_zoned(zone.clone()), Timestamp::now().to_zoned(zone));
    let clock = at.strftime("%H:%M");
    let (month, day) = (at.month().unsigned_abs(), at.day().unsigned_abs());
    if at.date() == now.date() {
        clock.to_string()
    } else if at.year() == now.year() {
        format!("{}, {clock}", short_date(month, day))
    } else {
        short_date_with_year(at.year(), month, day)
    }
}

impl EventEmitter<PanelEvent> for CommentsPanel {}

impl Focusable for CommentsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Panel for CommentsPanel {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = active
            .and_then(|active| active.item.as_ref())
            .and_then(|item| item.downcast::<NoteView>())
            .filter(|view| view.read(cx).preview().is_some());
        let note = view.map(|view| {
            let document = view.read(cx).document().clone();
            NoteComments::of(&self.vault, &document, cx)
        });
        self.writing.retain(|writing| writing.note.is_upgradable());
        if self.note != note {
            self.follow = note.as_ref().map(|note| {
                cx.observe_in(note, window, |this, _, window, cx| {
                    this.follow_draft(window, cx);
                })
            });
            self.note = note;
            self.follow_draft(window, cx);
        }
    }

    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft(window, cx);
        match self.composer(&Target::Draft) {
            Some(composer) => window.focus(&composer.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
    }
}

impl Render for CommentsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let parts = match self.note.clone() {
            Some(note) => self.threads(note.read(cx), cx),
            None => {
                let text = tr!("Open a note to see its comments");
                vec![sentence(text, Tone::Muted, cx).into_any_element()]
            }
        };
        div()
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .child(
                div()
                    .id("comments")
                    .size_full()
                    .px(rems_from_px(12.))
                    .pt(rems_from_px(8.))
                    .pb(rems_from_px(24.))
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(parts),
            )
            .child(Scrollbar::new("comments-scrollbar", self.scroll.clone()))
    }
}
