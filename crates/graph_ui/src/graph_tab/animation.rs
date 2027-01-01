use std::{sync::Arc, time::Duration};

use gpui::{Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled, Window, div};
use graph::Timeline;
use jiff::{Zoned, tz::TimeZone};
use ui::{Button, ControlSize, IconName, Label, Slider, Tone, menu_surface, rems_from_px};
use workspace::{Location, Workspace};

use super::GraphTab;
use crate::answer::files_at;

/// How long a file has before the next one comes, unless there are so many that it takes too long.
const FILE_TIME: Duration = Duration::from_millis(150);
const MOST_TIME: Duration = Duration::from_secs(20);
/// How often files come at most, so that the forces move the others in between.
const TICK: Duration = Duration::from_millis(100);
/// How warm a growing graph stays, so that the others make room.
pub(super) const WARMTH: f32 = 0.3;

/// The graph as it grew.
#[derive(Default)]
pub(super) struct Animation {
    /// Nothing until the first answer.
    pub timeline: Option<Arc<Timeline>>,
    pub part: f32,
    is_paused: bool,
    /// When files came the last time. Nothing while it does not run.
    last: Option<std::time::Instant>,
}

impl Animation {
    pub fn is_moving(&self) -> bool {
        !self.is_paused
    }

    /// Whether other files show after the time that passed.
    fn advance(&mut self, now: std::time::Instant) -> bool {
        let Some(timeline) = self.timeline.as_ref().filter(|_| !self.is_paused) else {
            self.last = None;
            return false;
        };
        let passed = now - *self.last.get_or_insert(now);
        if passed < TICK {
            return false;
        }
        self.last = Some(now);
        let whole = (FILE_TIME * timeline.files() as u32).min(MOST_TIME);
        let before = files_at(self.part, timeline);
        // Nobody sees the tab when much more time passed.
        self.part += passed.min(TICK * 2).div_duration_f32(whole);
        files_at(self.part, timeline) != before || self.part >= 1.
    }

    /// The day of the last file that shows.
    fn day(&self) -> Option<String> {
        let timeline = self.timeline.as_ref()?;
        let time = timeline.time(files_at(self.part, timeline))?;
        let time = Zoned::try_from(time)
            .ok()?
            .with_time_zone(TimeZone::system());
        Some(time.strftime("%b %-d, %Y").to_string())
    }
}

impl GraphTab {
    /// Shows the graph that the person looks at, or else the whole one, as it grew.
    pub(crate) fn animate_active(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let active = |workspace: &Workspace, cx: &gpui::App| -> Option<Entity<Self>> {
            workspace.pane().read(cx).active_item()?.downcast()
        };
        if active(workspace, cx).is_none() {
            let location = Location::new(Self::ID, None, serde_json::Value::Null);
            workspace.open(location, window, cx);
        }
        if let Some(graph) = active(workspace, cx) {
            graph.update(cx, Self::animate);
        }
    }

    /// Starts with the first file again.
    pub fn animate(&mut self, cx: &mut Context<Self>) {
        self.animation = Some(Animation::default());
        // From their last places the files would not move.
        self.known = Arc::default();
        self.moment_changed(cx);
    }

    pub fn is_animated(&self) -> bool {
        self.animation.is_some()
    }

    fn end_animation(&mut self, cx: &mut Context<Self>) {
        self.animation = None;
        self.moment_changed(cx);
    }

    fn moment_changed(&mut self, cx: &mut Context<Self>) {
        self.versions.moment += 1;
        cx.notify();
    }

    /// Runs in each render, so the time stands still while the tab is hidden.
    pub(super) fn advance_animation(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(animation) = &mut self.animation else {
            return;
        };
        if animation.is_moving() {
            window.request_animation_frame();
        }
        // The forces place what came last before more comes.
        if self.running.is_some() || self.answered != Some(self.versions) {
            return;
        }
        if animation.advance(cx.background_executor().now()) {
            self.versions.moment += 1;
            if animation.part >= 1. {
                self.animation = None;
            }
        }
    }

    pub(super) fn render_animation(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let animation = self.animation.as_ref()?;
        let (icon, label) = match animation.is_paused {
            true => (IconName::Play, "Play"),
            false => (IconName::Pause, "Pause"),
        };
        let pause = Button::icon_only("graph-animation-pause", icon, label)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(animation) = &mut this.animation {
                    animation.is_paused = !animation.is_paused;
                    cx.notify();
                }
            }));
        let stop = Button::icon_only("graph-animation-stop", IconName::Close, "End Animation")
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| this.end_animation(cx)));
        let on_change = cx.listener(|this, part: &f64, _, cx| {
            if let Some(animation) = &mut this.animation {
                animation.part = *part as f32;
                this.moment_changed(cx);
            }
        });
        let time = Slider::new(
            "graph-animation-time",
            "Time",
            animation.part.into(),
            0.0..=1.,
        )
        .on_change(move |part, window, cx| on_change(&part, window, cx));
        let day = Label::new(animation.day().unwrap_or_default()).tone(Tone::Muted);
        let controls = menu_surface(div().id("graph-animation"), cx)
            .occlude()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .p(rems_from_px(6.))
            .child(pause)
            .child(div().w(rems_from_px(120.)).child(time))
            .child(div().w(rems_from_px(90.)).child(day))
            .child(stop);
        let place = div()
            .absolute()
            .bottom(rems_from_px(14.))
            .left_0()
            .right_0();
        Some(place.flex().justify_center().child(controls))
    }
}
