use std::sync::atomic::Ordering;

use gpui::{
    App, AppContext, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div, px,
};
use jiff::{Timestamp, tz::TimeZone};
use language::{Text, short_date, tr};
use markdown_ui::ReadingText;
use settings_ui::{SettingsRow, SettingsSection};
use ui::{Button, ButtonVariant, Label, ProgressBar, Switch, ThemeContext, rems_from_px};

use crate::{
    STATUS_ROW,
    updater::{State, Updater},
};

/// What of the updates shows in one place of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    All,
    /// Only rows, for a section of another page.
    State,
    /// Only what is new in a version.
    News,
}

/// The state of the updates and what is new.
pub(crate) struct UpdatesPage {
    shows: Shows,
    updater: Entity<Updater>,
    notes: Option<Entity<ReadingText>>,
    _follow: Subscription,
}

fn button(
    id: &'static str,
    label: Text,
    variant: ButtonVariant,
    is_disabled: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let button = Button::new(id, label)
        .variant(variant)
        .disabled(is_disabled)
        .on_click(move |_, window, cx| press(window, cx));
    div().debug_selector(|| id.to_owned()).child(button)
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.)
}

fn time(at: Timestamp) -> String {
    let at = at.to_zoned(TimeZone::system());
    let day = short_date(at.month().unsigned_abs(), at.day().unsigned_abs());
    format!("{day}, {}", at.strftime("%H:%M"))
}

impl UpdatesPage {
    pub fn new(shows: Shows, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let updater = Updater::of(cx);
        let mut this = Self {
            shows,
            _follow: cx.observe_in(&updater, window, |this, _, window, cx| {
                this.show_notes(window, cx);
                cx.notify();
            }),
            updater,
            notes: None,
        };
        this.show_notes(window, cx);
        this
    }

    fn show_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let notes = self.updater.read(cx).news().map(|(_, notes)| notes);
        let notes = notes.filter(|notes| !notes.trim().is_empty());
        let shown = self.notes.as_ref().map(|shown| shown.read(cx).text());
        if shown != notes.as_ref() {
            self.notes = notes.map(|notes| cx.new(|cx| ReadingText::new(notes, window, cx)));
        }
    }

    fn status(&self, cx: &App) -> SettingsRow {
        let updater = self.updater.read(cx);
        let state = updater.state();
        let title = match state {
            State::NotChecked | State::Checking | State::UpToDate | State::Failed(_) => {
                format!("Pitaya {}", updater.current())
            }
            State::Available(update, _) => {
                tr!("Pitaya {version} is available", version = update.version)
            }
            State::Downloading { update, .. } => {
                tr!("Pitaya {version} is on its way", version = update.version)
            }
            State::Ready(update, _) => tr!("Pitaya {version} is ready", version = update.version),
        };
        let checked = updater.checked().map(time);
        let description = match state {
            State::NotChecked => tr!("Not checked yet").to_string(),
            State::Checking => tr!("Looking for a new version").to_string(),
            State::UpToDate => {
                let checked = checked.unwrap_or_default();
                tr!("This is the latest version. Last checked {checked}")
            }
            State::Available(_, obstacle) => tr!("{obstacle}. Download it from its page"),
            State::Downloading { done, size, .. } => {
                let (done, size) = (done.load(Ordering::Relaxed), size.load(Ordering::Relaxed));
                tr!(
                    "{done} of {size}",
                    done = megabytes(done),
                    size = megabytes(size)
                )
            }
            State::Ready(..) if updater.installs_on_quit(cx) => {
                tr!("It takes the place of this version when Pitaya quits").to_string()
            }
            State::Ready(..) => tr!("It waits until you restart Pitaya from here").to_string(),
            State::Failed(_) => tr!(
                "Last checked {checked}",
                checked = checked.unwrap_or_default()
            ),
        };
        let problem = match state {
            State::Failed(problem) => Some(problem.clone()),
            _ => updater.failure_text(),
        };
        SettingsRow::new(STATUS_ROW, title)
            .description(description)
            .problem(problem)
            .child(self.button(cx))
    }

    fn button(&self, cx: &App) -> Div {
        let updater = self.updater.clone();
        let state = self.updater.read(cx).state();
        if let State::Ready(..) = state {
            let restart = move |_: &mut Window, cx: &mut App| updater.update(cx, Updater::restart);
            let id = "updates.restart";
            return button(
                id,
                tr!("Restart Now"),
                ButtonVariant::Default,
                false,
                restart,
            );
        }
        if let State::Available(update, _) = state {
            let page = update.page.to_string();
            let open = move |_: &mut Window, cx: &mut App| cx.open_url(&page);
            let (id, label) = ("updates.page", tr!("Open Download Page"));
            return button(id, label, ButtonVariant::Default, false, open);
        }
        let check = move |_: &mut Window, cx: &mut App| updater.update(cx, Updater::check);
        let label = match state {
            State::Failed(_) => tr!("Try Again"),
            _ => tr!("Check for Updates"),
        };
        let id = "updates.check";
        button(id, label, ButtonVariant::Secondary, state.is_busy(), check)
    }

    fn progress(&self, cx: &App) -> Option<Div> {
        let State::Downloading { done, size, .. } = self.updater.read(cx).state() else {
            return None;
        };
        let size = size.load(Ordering::Relaxed).max(1);
        let share = done.load(Ordering::Relaxed) as f32 / size as f32;
        let bar = ProgressBar::new("updates.progress", tr!("Download"), share);
        Some(div().px(rems_from_px(16.)).py(rems_from_px(12.)).child(bar))
    }

    fn install_choice(&self, cx: &App) -> Option<SettingsRow> {
        let updater = self.updater.read(cx);
        if !matches!(updater.state(), State::Ready(..)) || updater.failure().is_some() {
            return None;
        }
        let (id, label) = ("updates.on-quit", tr!("Install when Pitaya quits"));
        let switch = Switch::new(id, label, updater.installs_on_quit(cx))
            .hide_label()
            .on_toggle(|is_on, _, cx| Updater::set_installs_on_quit(is_on, cx));
        Some(SettingsRow::new(id, label).child(switch))
    }

    fn news(&self, cx: &App) -> Option<Div> {
        let notes = self.notes.clone()?;
        let title = tr!(
            "What’s New in {version}",
            version = self.updater.read(cx).news()?.0
        );
        let title = Label::new(title).weight(FontWeight::SEMIBOLD);
        Some(
            div()
                .child(div().px(rems_from_px(16.)).child(title))
                .child(notes),
        )
    }
}

impl Render for UpdatesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().flex().flex_col();
        if self.shows == Shows::State {
            let choice = self.install_choice(cx);
            let divider = cx.theme().colors.settings_group_divider;
            let line = div().ml(rems_from_px(16.)).h(px(1.)).bg(divider);
            return page
                .child(self.status(cx))
                .children(self.progress(cx))
                .children(choice.is_some().then_some(line))
                .children(choice);
        }
        let page = page.gap(rems_from_px(20.)).children(self.news(cx));
        if self.shows == Shows::News {
            return page;
        }
        page.child(
            SettingsSection::untitled()
                .child(self.status(cx))
                .children(self.progress(cx))
                .children(self.install_choice(cx)),
        )
    }
}
