//! What came of an import, for the person who started it.

use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, div, prelude::FluentBuilder,
};
use import::{Import, ImportError};
use plugin_ui::PluginOffers;
use settings_ui::DialogHeader;
use ui::{Button, ButtonVariant, Label, rems_from_px};
use vault::VaultPath;
use workspace::Workspace;

use crate::parts::{buttons, count, frame, heading, left_out_lines, muted, story_part};

type Line = (String, Option<String>);

/// A page of the other app that the person may need after the import.
pub(crate) struct Advice {
    pub text: &'static str,
    pub label: &'static str,
    pub address: &'static str,
}

#[derive(Default)]
pub(crate) struct Outcome {
    pub title: String,
    /// Whether it came to the end.
    pub is_whole: bool,
    /// What to know before the lists.
    pub notes: Vec<String>,
    pub parts: Vec<(&'static str, Vec<Line>)>,
    /// What came into the settings of the vault.
    pub added: Vec<String>,
    /// Turns on what was on in the other app. Nothing runs before the person agrees.
    pub offers: Option<Entity<PluginOffers>>,
    pub advice: Option<Advice>,
    pub report: Option<VaultPath>,
}

impl Outcome {
    pub fn of(import: &Import) -> Self {
        let came = import.notes + import.attachments;
        let folder = &import.folder;
        let title = match (came, import.here, &import.stopped) {
            (0, _, Some(ImportError::Cancelled)) => "Import cancelled. Nothing new came".to_owned(),
            (0, _, Some(_)) => "The import stopped. Nothing new came".to_owned(),
            (0, 0, None) => format!("There was nothing to bring into “{folder}”"),
            (0, _, None) => format!("Everything was in “{folder}” already"),
            _ => came_into(folder, import.notes, import.attachments),
        };
        let mut notes = Vec::new();
        match &import.stopped {
            None => {}
            Some(ImportError::Cancelled) => notes.push(
                "It was cancelled before the end. Import again to bring the rest. What is here \
                 already does not come twice."
                    .to_owned(),
            ),
            Some(error) => notes.push(format!(
                "It stopped before the end: {error}. Import again to bring the rest. What is here \
                 already does not come twice."
            )),
        }
        if came > 0 && import.here > 0 {
            let here = count(import.here, "file");
            notes.push(format!("{here} came before and stayed as they are here."));
        }
        if import.came_back > 0 {
            let back = count(import.came_back, "file");
            notes.push(format!(
                "{back} came before, had been deleted here, and came again."
            ));
        }
        let plain = |lines: Vec<String>| lines.into_iter().map(|line| (line, None)).collect();
        let findings = import.findings.iter().map(|(finding, count, examples)| {
            (format!("{finding} ({count})"), Some(examples.join(", ")))
        });
        Self {
            title,
            is_whole: import.stopped.is_none(),
            notes,
            parts: vec![
                ("Still missing", plain(missing_lines(&import.missing))),
                (
                    "Did not come along",
                    plain(left_out_lines(&import.left_out)),
                ),
                ("Different here", findings.collect()),
            ],
            report: import.report.clone(),
            ..Self::default()
        }
    }

    /// Adds lines to a part, which comes last when it is new.
    pub fn add(&mut self, title: &'static str, lines: impl IntoIterator<Item = Line>) {
        match self.parts.iter_mut().find(|(own, _)| *own == title) {
            Some((_, own)) => own.extend(lines),
            None => self.parts.push((title, lines.into_iter().collect())),
        }
    }

    /// Whether there is more to see than the title.
    pub fn has_something(&self) -> bool {
        !self.notes.is_empty()
            || !self.added.is_empty()
            || self.offers.is_some()
            || self.advice.is_some()
            || self.report.is_some()
            || self.parts.iter().any(|(_, lines)| !lines.is_empty())
    }
}

fn came_into(folder: &VaultPath, notes: usize, others: usize) -> String {
    let files = match (notes, others) {
        (notes, 0) => count(notes, "note"),
        (0, others) => count(others, "other file"),
        _ => format!(
            "{} and {}",
            count(notes, "note"),
            count(others, "other file")
        ),
    };
    format!("{files} came into “{folder}”")
}

fn missing_lines(missing: &[String]) -> Vec<String> {
    const MOST_SHOWN: usize = 5;
    let mut lines = missing[..missing.len().min(MOST_SHOWN)].to_vec();
    let hidden = missing.len() - lines.len();
    if hidden > 0 {
        lines.push(format!("and {hidden} more"));
    }
    lines
}

/// Shows an [`Outcome`].
pub(crate) struct ResultDialog {
    outcome: Rc<Outcome>,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    _offers: Option<Subscription>,
}

impl ResultDialog {
    pub fn new(
        outcome: Rc<Outcome>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let offers = outcome.offers.as_ref();
        Self {
            _offers: offers.map(|offers| cx.observe(offers, |_, _, cx| cx.notify())),
            outcome,
            workspace,
            focus: cx.focus_handle(),
        }
    }

    fn story(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let outcome = &self.outcome;
        let parts = outcome.parts.iter();
        let parts = parts.filter_map(|(title, lines)| story_part(title, lines.clone(), cx));
        let offers = outcome.offers.clone().map(|offers| {
            let title = "Plugins that were on in Obsidian";
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(6.))
                .child(Label::new(title).weight(FontWeight::MEDIUM))
                .child(offers)
        });
        let advice = outcome.advice.as_ref().map(|advice| {
            let address = advice.address;
            let button = Button::new("advice", advice.label).variant(ButtonVariant::Secondary);
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(rems_from_px(8.))
                .child(muted(advice.text.to_owned(), cx))
                .child(button.on_click(move |_, _, cx| cx.open_url(address)))
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .pb(rems_from_px(2.))
            .child(heading(outcome.title.clone()))
            .children(outcome.notes.iter().map(|note| muted(note.clone(), cx)))
            .children(parts)
            .when(!outcome.added.is_empty(), |story| {
                let text = format!("Also taken over: {}.", outcome.added.join(", "));
                story.child(muted(text, cx))
            })
            .children(offers)
            .children(advice)
    }
}

impl EventEmitter<DismissEvent> for ResultDialog {}

impl Focusable for ResultDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ResultDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offers = self.outcome.offers.clone();
        let offers = offers.filter(|offers| offers.read(cx).is_open());
        let is_open = offers.is_some();
        let turn_on = offers.map(|offers| {
            let chosen = offers.read(cx).chosen_count(cx);
            let label = format!("Turn On {}", count(chosen, "Plugin"));
            div().debug_selector(|| "import.turn-on".into()).child(
                Button::new("turn-on", label)
                    .disabled(chosen == 0)
                    .on_click(move |_, _, cx| offers.update(cx, PluginOffers::turn_on)),
            )
        });
        let report = self.outcome.report.clone().map(|report| {
            Button::new("report", "Open Report")
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.emit(DismissEvent);
                    let report = report.clone();
                    this.workspace
                        .update(cx, |workspace, cx| {
                            workspace.open_path(report, None, window, cx)
                        })
                        .ok();
                }))
        });
        let done = Button::new("done", if is_open { "Leave Them Off" } else { "Done" })
            .when(is_open, |it| it.variant(ButtonVariant::Secondary))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let story = div().id("story").min_h_0().overflow_y_scroll();
        let content = div()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .debug_selector(|| "import.done".into())
            .child(story.child(self.story(cx)))
            .child(
                buttons()
                    .flex_none()
                    .children(report)
                    .child(done)
                    .children(turn_on),
            );
        let this = cx.weak_entity();
        let header = DialogHeader::new("Import Result", move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
