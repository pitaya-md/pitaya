//! One thing at a time that waits for the person, with its question and the answers right below.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Rems, Role, SharedString, StatefulInteractiveElement,
    Styled, Window, div, relative,
};
use language::{Text, tr};
use memory::{
    Status,
    store::{Action, Decision, Disputed, Doubt},
};
use row_list::Row;
use search::plain_text;
use ui::{
    Button, ButtonVariant, Card, ControlSize, Icon, IconName, Label, SegmentedControl,
    ThemeContext, rems_from_px,
};
use vault::VaultPath;

use super::{
    MemoryPage,
    correction::Correction,
    detail::{
        Content, Shown, ShownSuggestion, ShownUnreviewed, changed, is_repeated, line, replaced,
        scrolled, small,
    },
    rows::is_new,
    words::{agent_name, body, name, title, when},
};

const WIDTH: Rems = rems_from_px(560.);
const OPEN_HEIGHT: Rems = rems_from_px(26.);

/// Keeps the marks of lists, which plain text would leave out.
fn marked(text: &str) -> String {
    let lines = text.split_inclusive('\n').map(|line| {
        let item = line.trim_start();
        let indent = &line[..line.len() - item.len()];
        if let Some(rest) = item.strip_prefix(['-', '*', '+'])
            && let Some(rest) = rest.strip_prefix(' ')
        {
            return format!("{indent}• {rest}");
        }
        let number = item.trim_start_matches(|letter: char| letter.is_ascii_digit());
        match number.strip_prefix(". ") {
            Some(rest) if number.len() < item.len() => {
                let digits = &item[..item.len() - number.len()];
                format!("{indent}{digits}.\u{a0}{rest}")
            }
            _ => line.to_owned(),
        }
    });
    lines.collect()
}

fn asked(shown: &Shown) -> String {
    match shown {
        Shown::Suggestion(shown) => {
            let suggestion = &shown.open.suggestion;
            let name = name(&suggestion.path);
            match suggestion.before {
                Some(_) => tr!("Change “{name}”?"),
                None => tr!("Create “{name}”?"),
            }
        }
        Shown::Unreviewed(shown) if shown.memory.memory.status == Status::Superseded => {
            tr!("Is this no longer true?").to_string()
        }
        Shown::Unreviewed(shown) if is_new(&shown.memory) => tr!("Is this right?").to_string(),
        Shown::Unreviewed(_) => tr!("Is this change right?").to_string(),
        Shown::Doubt(_) => tr!("Which one is true?").to_string(),
        Shown::Memory(_) | Shown::Change(_) => shown.title().to_string(),
    }
}

fn framed(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .px(rems_from_px(16.))
        .py(rems_from_px(12.))
        .rounded(theme.metrics.radius)
        .border_1()
        .border_color(theme.colors.border_subtle)
}

impl MemoryPage {
    pub(super) fn review_page(&self, cx: &Context<Self>) -> AnyElement {
        let parts = match (self.correction(), &self.shown) {
            (Some(correction), _) => Some((
                tr!("Correct “{title}”", title = correction.title),
                correction.about.clone(),
                Self::correcting(correction, cx),
                self.correction_footer(cx),
            )),
            (None, Some(shown)) => Some((
                asked(shown),
                shown.about(),
                self.asked_about(shown, cx),
                self.answers(shown, cx),
            )),
            (None, None) => None,
        };
        let news = self.news.as_ref().map(|news| self.render_news(news, cx));
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .px(rems_from_px(20.))
            .track_focus(&self.list.focus_handle(cx))
            .on_key_down(cx.listener(Self::step_with_key));
        let Some((question, about, content, answers)) = parts else {
            return page
                .child(div().flex_1().min_h_0().child(self.nothing(cx)))
                .children(news)
                .into_any_element();
        };
        let question = div()
            .id("memory-question")
            .flex_1()
            .min_w_0()
            .text_size(rems_from_px(18.))
            .line_height(relative(1.3))
            .font_weight(FontWeight::SEMIBOLD)
            .role(Role::Heading)
            .child(question);
        let head = div()
            .flex_none()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(rems_from_px(12.))
                    .child(question)
                    .children(self.steps(cx)),
            )
            .child(small(about));
        let column = div()
            .w_full()
            .max_w(WIDTH)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .pt(rems_from_px(24.))
            .pb(rems_from_px(16.))
            .child(head)
            .child(div().min_h_0().flex().flex_col().child(content))
            .child(answers);
        page.child(column).children(news).into_any_element()
    }

    /// Which of all that waits shows, and the way to the others.
    fn steps(&self, cx: &Context<Self>) -> Option<Div> {
        let list = self.list.read(cx);
        let selected = list.selected()?.key()?;
        let count = list.rows().len();
        let mut rows = list.rows().iter();
        let index = rows.position(|row| row.key().as_ref() == Some(&selected))?;
        let step = |id: &'static str, icon, label, by, is_possible: bool| {
            let button = Button::icon_only(id, icon, label)
                .size(ControlSize::Small)
                .disabled(!is_possible)
                .on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)));
            div().debug_selector(|| id.into()).child(button)
        };
        (count > 1).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(rems_from_px(2.))
                .child(step(
                    "memory.previous",
                    IconName::ChevronLeft,
                    tr!("Previous"),
                    -1,
                    index > 0,
                ))
                .child(small(tr!("{number} of {count}", number = index + 1)))
                .child(step(
                    "memory.next",
                    IconName::ChevronRight,
                    tr!("Next"),
                    1,
                    index + 1 < count,
                ))
        })
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            let selected = list.selected().and_then(Row::key);
            let mut rows = list.rows().iter();
            let index = rows.position(|row| row.key() == selected);
            let next = index.and_then(|index| index.checked_add_signed(by));
            let next = next.and_then(|index| list.rows().get(index)?.key());
            if let Some(key) = next {
                list.select_key(&key, cx);
            }
        });
    }

    fn step_with_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.list.focus_handle(cx).is_focused(window) {
            return;
        }
        let by = match event.keystroke.key.as_str() {
            "left" | "up" => -1,
            "right" | "down" => 1,
            _ => return,
        };
        self.step(by, cx);
        cx.stop_propagation();
    }

    fn asked_about(&self, shown: &Shown, cx: &Context<Self>) -> AnyElement {
        match shown {
            Shown::Suggestion(shown) => self.suggestion(shown, cx),
            Shown::Doubt(doubt) => self.doubt(doubt, cx),
            Shown::Unreviewed(shown) => Self::unreviewed(shown, cx),
            Shown::Memory(_) | Shown::Change(_) => div().into_any_element(),
        }
    }

    fn unreviewed(shown: &ShownUnreviewed, cx: &App) -> AnyElement {
        let memory = &shown.memory;
        let title = Label::new(title(&memory.memory, &memory.path)).weight(FontWeight::SEMIBOLD);
        let old = replaced(tr!("Takes the place of"), &shown.replaced, cx);
        match &shown.content {
            Content::Text(text) => {
                let card = framed(cx).child(title).child(text.clone());
                scrolled("memory-text")
                    .child(card)
                    .children(old)
                    .into_any_element()
            }
            Content::Changed(changes) => div()
                .w_full()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(rems_from_px(10.))
                .child(title)
                .child(changed(
                    changes.view(tr!("Only its properties changed.")),
                    cx,
                ))
                .children(old)
                .into_any_element(),
        }
    }

    fn answers(&self, shown: &Shown, cx: &Context<Self>) -> Div {
        match shown {
            Shown::Suggestion(shown) => self.suggestion_footer(shown, cx),
            Shown::Unreviewed(shown) => self.unreviewed_footer(shown, cx),
            Shown::Doubt(doubt) => self.doubt_footer(doubt, cx),
            Shown::Memory(_) | Shown::Change(_) => div(),
        }
    }

    fn doubt(&self, doubt: &Doubt, cx: &Context<Self>) -> AnyElement {
        let is_answerable = self.may_decide(doubt, cx);
        let sides = [
            (&doubt.old, Decision::KeepOld, "memory.keep-old"),
            (&doubt.new, Decision::KeepNew, "memory.keep-new"),
        ];
        let sides = sides.map(|(side, decision, selector)| {
            self.side_of_doubt(side, decision, selector, is_answerable, cx)
        });
        scrolled("memory-doubt")
            .gap(rems_from_px(10.))
            .children(sides)
            .into_any_element()
    }

    /// A press anywhere on it says that it is the true one.
    fn side_of_doubt(
        &self,
        side: &Disputed,
        decision: Decision,
        selector: &'static str,
        is_answerable: bool,
        cx: &Context<Self>,
    ) -> Div {
        let memory = &side.memory;
        let writer = match &memory.agent {
            Some(agent) => agent_name(Some(agent)),
            None => tr!("A person").to_string(),
        };
        let about = [
            Some(writer),
            memory.created.map(when),
            memory.project.clone(),
        ];
        let about: Vec<_> = about.into_iter().flatten().collect();
        let title = title(memory, &side.path);
        let text = plain_text(&marked(body(&side.text, &title)))
            .trim()
            .to_owned();
        let path = side.path.clone();
        let open = Button::new((selector, 1_usize), tr!("Open Note"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_note(path.clone(), window, cx);
            }));
        let name = SharedString::from(format!("{title}. {text}"));
        let words = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .px(rems_from_px(16.))
            .py(rems_from_px(12.))
            .child(Label::new(title).weight(FontWeight::SEMIBOLD))
            .children((!text.is_empty()).then(|| div().child(text)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(OPEN_HEIGHT)
                    .pr(rems_from_px(100.))
                    .child(small(about.join(" · "))),
            );
        let card = Card::new(selector, name).child(words);
        let card = match is_answerable && !self.is_answering {
            true => card.on_click(cx.listener(move |this, event, _, cx| {
                if !is_repeated(event) {
                    this.decide(decision, cx);
                }
            })),
            false => card,
        };
        div()
            .debug_selector(|| selector.into())
            .relative()
            .flex_none()
            .child(card)
            .child(
                div()
                    .debug_selector(move || format!("{selector}-note"))
                    .absolute()
                    .bottom(rems_from_px(12.))
                    .right(rems_from_px(8.))
                    .h(OPEN_HEIGHT)
                    .flex()
                    .items_center()
                    .child(open),
            )
    }

    /// Between the suggestion and what changed in the note since, when they do not go together.
    fn choice(shows_since: bool, cx: &Context<Self>) -> AnyElement {
        let this = cx.weak_entity();
        let labels = [tr!("Suggestion"), tr!("Changed Since")];
        SegmentedControl::new(
            "what",
            tr!("What to show"),
            labels,
            usize::from(shows_since),
        )
        .on_select(move |index, _, cx| {
            this.update(cx, |this, cx| {
                if let Some(Shown::Suggestion(shown)) = &mut this.shown {
                    shown.shows_since = index == 1;
                    cx.notify();
                }
            })
            .ok();
        })
        .into_any_element()
    }

    fn correcting(correction: &Correction, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let field = div()
            .debug_selector(|| "memory.correction".into())
            .w_full()
            .px(rems_from_px(14.))
            .py(rems_from_px(12.))
            .rounded(theme.metrics.radius)
            .bg(theme.colors.input)
            .border_1()
            .border_color(theme.colors.border_focus)
            .child(correction.field.clone());
        field.into_any_element()
    }

    fn suggestion(&self, shown: &ShownSuggestion, cx: &Context<Self>) -> AnyElement {
        let this = cx.weak_entity();
        let set_accepted = move |hunk, is_accepted, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if let Some(Shown::Suggestion(shown)) = &mut this.shown {
                    shown.review.set_accepted(hunk, is_accepted);
                    cx.notify();
                }
            })
            .ok();
        };
        let suggestion = &shown.open.suggestion;
        let obstacle = shown.obstacle();
        let is_answerable = obstacle.is_none() && self.may_write(&suggestion.path, cx);
        let changes = match &shown.since {
            Some(since) if shown.shows_since => since.view(tr!("The text is the same.")),
            _ => shown.hunks.view(
                &shown.review,
                is_answerable.then(|| Rc::new(set_accepted) as _),
            ),
        };
        let reason = suggestion.reason.as_ref().map(|reason| {
            let agent = agent_name(Some(&suggestion.agent));
            line(tr!("{agent} says: “{reason}”", reason = reason.as_str()))
        });
        let notice = obstacle.map(|reason| {
            div()
                .debug_selector(|| "agents.obstacle".into())
                .flex()
                .flex_none()
                .gap(rems_from_px(10.))
                .child(Icon::new(IconName::TriangleWarning).color(cx.theme().colors.warning_text))
                .child(div().flex_1().min_w_0().child(reason.as_str()))
        });
        div()
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .children(shown.since.is_some().then(|| {
                div()
                    .flex()
                    .flex_none()
                    .child(Self::choice(shown.shows_since, cx))
            }))
            .children(reason)
            .children(notice)
            .child(changed(changes, cx))
            .into_any_element()
    }

    fn reject_button(&self, label: Text, cx: &Context<Self>) -> Div {
        self.button(
            "agents.reject",
            label,
            ButtonVariant::Ghost,
            false,
            |this, _, cx| this.reject(cx),
            cx,
        )
    }

    fn correct_button(&self, cx: &Context<Self>) -> Div {
        self.button(
            "agents.correct",
            tr!("Correct"),
            ButtonVariant::Outline,
            false,
            |this, window, cx| this.correct(window, cx),
            cx,
        )
    }

    fn accept_button(&self, label: String, is_disabled: bool, cx: &Context<Self>) -> Div {
        self.button(
            "agents.accept",
            label,
            ButtonVariant::Default,
            is_disabled,
            |this, _, cx| this.accept(cx),
            cx,
        )
    }

    fn quiet_open(&self, path: &VaultPath, cx: &Context<Self>) -> Option<Div> {
        let open = self.open_button(path.clone(), tr!("Open Note"), ButtonVariant::Ghost, cx)?;
        Some(div().child(open))
    }

    fn suggestion_footer(&self, shown: &ShownSuggestion, cx: &Context<Self>) -> Div {
        let suggestion = &shown.open.suggestion;
        if let Some(divergence) = &shown.open.divergence {
            let text = suggestion.after.clone();
            let copy = Button::new("copy", tr!("Copy Suggested Text"))
                .variant(ButtonVariant::Outline)
                .icon(IconName::Copy)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                });
            let path = suggestion.path.clone();
            let open = divergence.current.as_ref();
            let open = open
                .and_then(|_| self.open_button(path, tr!("Open Note"), ButtonVariant::Outline, cx));
            let buttons = open.into_iter().chain([copy]);
            return self.buttons(
                None,
                [self.reject_button(tr!("Dismiss"), cx)]
                    .into_iter()
                    .chain(buttons.map(|button| div().child(button)))
                    .collect(),
                cx,
            );
        }
        let open = self.quiet_open(&suggestion.path, cx);
        let reject = self.reject_button(tr!("Reject"), cx);
        if !self.may_write(&suggestion.path, cx) {
            let only_read = small(tr!("You can only read this note, so you cannot accept it."));
            return self.buttons(open, vec![div().child(only_read), reject], cx);
        }
        let hunks = shown.review.hunks();
        let taken = hunks.iter().filter(|hunk| hunk.is_accepted).count();
        let label = match (&suggestion.before, taken == hunks.len()) {
            (None, _) => tr!("Create Note").to_string(),
            (Some(_), true) => tr!("Accept").to_string(),
            (Some(_), false) => tr!("Accept {taken} of {hunks}", hunks = hunks.len()),
        };
        let mut buttons = vec![self.accept_button(label, taken == 0, cx)];
        if taken > 0 {
            buttons.insert(0, self.correct_button(cx));
        }
        buttons.insert(0, reject);
        self.buttons(open, buttons, cx)
    }

    fn unreviewed_footer(&self, shown: &ShownUnreviewed, cx: &Context<Self>) -> Div {
        let memory = &shown.memory;
        let open = self.quiet_open(&memory.path, cx);
        if !self.may_write(&memory.path, cx) {
            return self.buttons(
                open,
                vec![div().child(small(tr!("You can only read this note.")))],
                cx,
            );
        }
        let last = memory.changes.last().map(|change| change.action);
        let reject = last.map(|action| match action {
            Action::Create | Action::Supersede if is_new(memory) => {
                self.reject_button(tr!("Reject"), cx)
            }
            _ => self.reject_button(tr!("Undo This Change"), cx),
        });
        let accept = self.accept_button(tr!("Accept").to_string(), false, cx);
        let is_active = memory.memory.status == Status::Active;
        let correct = is_active.then(|| self.correct_button(cx));
        let buttons = reject.into_iter().chain(correct).chain([accept]);
        self.buttons(open, buttons.collect(), cx)
    }

    fn may_decide(&self, doubt: &Doubt, cx: &App) -> bool {
        let mut sides = [&doubt.new, &doubt.old].into_iter();
        sides.all(|side| self.may_write(&side.path, cx))
    }

    fn doubt_footer(&self, doubt: &Doubt, cx: &Context<Self>) -> Div {
        let last = match self.may_decide(doubt, cx) {
            true => self.button(
                "memory.keep-both",
                tr!("Both Are True"),
                ButtonVariant::Outline,
                false,
                |this, _, cx| this.decide(Decision::KeepBoth, cx),
                cx,
            ),
            false => div().child(small(tr!(
                "You cannot write to both notes, so you cannot decide."
            ))),
        };
        self.buttons(None, vec![last], cx)
    }

    fn correction_footer(&self, cx: &Context<Self>) -> Div {
        let cancel = self.button(
            "agents.cancel",
            tr!("Cancel"),
            ButtonVariant::Ghost,
            false,
            |this, window, cx| this.drop_correction(window, cx),
            cx,
        );
        let accept = self.button(
            "agents.accept-text",
            tr!("Accept This Text"),
            ButtonVariant::Default,
            false,
            |this, _, cx| this.accept_correction(cx),
            cx,
        );
        self.buttons(None, vec![cancel, accept], cx)
    }

    pub(super) fn focus_correction(&self, window: &mut Window, cx: &mut App) {
        if let Some(correction) = self.correction() {
            window.focus(&correction.field.focus_handle(cx), cx);
        }
    }
}
