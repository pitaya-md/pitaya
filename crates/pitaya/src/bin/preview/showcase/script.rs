//! What the showcase does, from the first start of the app to the numbers at the end.

use std::{
    fs, iter,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Context as _;
use gpui::{AsyncApp, Bounds, Entity, Pixels, Point, Role, WindowHandle, point, px};
use graph::Place;
use graph_ui::GraphTab;
use pitaya::measure::Measurement;
use ui::Camera;
use workspace::{Shell, Workspace, actions::FocusSidebar};

use super::{
    actor::{Actor, Thing},
    report::{self, Live},
};
use crate::study;

const REPORT: &str = "Benchmark.md";
/// The middle of the note, where the wheel scrolls it.
const PAGE: Point<Pixels> = point(px(1_120.), px(400.));
/// The first note below the folders.
const FIRST: &str = "Abbasid Caliphate";
/// Farther than the list is long, so it stops at its end.
const TO_THE_TOP: f32 = -TO_THE_BOTTOM;
const TO_THE_BOTTOM: f32 = 9_000.;
const PATIENCE: Duration = Duration::from_secs(8);
const WRITTEN: &str = "\n\n## In my own words\nThe slope of $x^2$ is $f'(x) = 2x$, so at $x = 3$ the curve climbs ==six steps== for each step to the right.";

pub struct Showcase<'a> {
    pub actor: &'a Actor,
    pub window: WindowHandle<Shell>,
    pub vault: &'a Path,
    pub measurement: &'a Measurement,
}

impl Showcase<'_> {
    /// Answers the text of the report.
    pub async fn play(&self, cx: &mut AsyncApp) -> anyhow::Result<String> {
        self.start(cx).await?;
        self.reads_notes(cx).await?;
        self.shows_tasks_and_databases(cx).await?;
        self.shows_maps(cx).await?;
        self.searches(cx).await?;
        self.opens_notes(cx).await
    }

    async fn start(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let actor = self.actor;
        actor.click_on("Use without an account", cx).await?;
        actor.wait(900, cx).await?;
        actor.click_on("Open a folder of this computer", cx).await?;
        actor.wait(1_500, cx).await?;
        actor.click_on("Continue", cx).await?;
        actor.wait(900, cx).await?;
        actor.click_on("Dark", cx).await?;
        actor.wait(1_000, cx).await?;
        actor.click_on("Light", cx).await?;
        actor.wait(700, cx).await?;
        actor.click_on("Open Vault", cx).await?;
        actor.wait(1_500, cx).await
    }

    /// A row of the sidebar, which scrolls when the row is out of sight.
    async fn row(&self, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Thing> {
        let actor = self.actor;
        let ways = iter::once(0.)
            .chain([280.; 2])
            .chain([TO_THE_TOP])
            .chain([280.; 5]);
        for down in ways {
            let tree = self.files(cx)?;
            if down != 0. {
                if !tree.contains(&actor.at()) {
                    actor.go(tree.center(), cx).await?;
                }
                actor.scroll(down, 260., cx).await?;
                actor.wait(60, cx).await?;
            }
            let is_it = |thing: &Thing| {
                thing.role == Role::TreeItem
                    && thing.name == name
                    && tree.contains(&thing.bounds.center())
            };
            if actor.things(cx)?.iter().any(is_it) {
                return actor.find(name, cx, is_it).await;
            }
        }
        anyhow::bail!("the sidebar has no {name}")
    }

    /// Where the sidebar has the list of the files.
    fn files(&self, cx: &mut AsyncApp) -> anyhow::Result<Bounds<Pixels>> {
        let things = self.actor.things(cx)?;
        let tree = things.iter().find(|thing| thing.role == Role::Tree);
        Ok(tree.context("the sidebar shows no files")?.bounds)
    }

    async fn open_row(&self, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let row = self.row(name, cx).await?;
        self.actor.click(&row, cx).await
    }

    async fn reads_notes(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let actor = self.actor;
        let is_pinned = |thing: &Thing| thing.role == Role::ListItem && thing.name == "Home";
        let home = actor.find("Home", cx, is_pinned).await?;
        actor.click(&home, cx).await?;
        actor.wait(1_200, cx).await?;
        actor.go(PAGE, cx).await?;
        actor.scroll(280., 1_000., cx).await?;
        actor.wait(500, cx).await?;
        actor.scroll(700., 1_500., cx).await?;
        actor.wait(1_500, cx).await?;
        actor.scroll(-420., 800., cx).await?;
        actor.wait(300, cx).await?;
        let is_link = |thing: &Thing| thing.role == Role::Link && thing.name == "Derivatives";
        let link = actor.find("link", cx, is_link).await?;
        actor.click(&link, cx).await?;
        actor.wait(1_400, cx).await?;

        actor.go(PAGE, cx).await?;
        actor.scroll(430., 1_200., cx).await?;
        actor.wait(1_300, cx).await?;
        actor.scroll(2_000., 1_900., cx).await?;
        actor.wait(700, cx).await?;
        let is_last =
            |thing: &Thing| thing.role == Role::TextRun && thing.name.starts_with(" and Leibniz");
        let last = actor.find("last line", cx, is_last).await?;
        let end = point(px(1_070.), last.bounds.center().y);
        actor.go(end, cx).await?;
        actor.press(cx).await?;
        actor.wait(300, cx).await?;
        actor.write(WRITTEN, cx).await?;
        actor.wait(1_500, cx).await?;

        actor.shortcut("o", cx)?;
        actor.wait(700, cx).await?;
        actor.write("mandel", cx).await?;
        actor.wait(700, cx).await?;
        actor.write("\n", cx).await?;
        actor.wait(1_000, cx).await?;
        actor.scroll(260., 900., cx).await?;
        actor.wait(1_300, cx).await
    }

    async fn shows_tasks_and_databases(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let actor = self.actor;
        let is_tasks =
            |thing: &Thing| thing.role == Role::Button && thing.name.starts_with("Tasks");
        let tasks = actor.find("Tasks", cx, is_tasks).await?;
        actor.click(&tasks, cx).await?;
        actor.wait(1_800, cx).await?;
        let is_box = |thing: &Thing| thing.role == Role::CheckBox;
        let books = actor.find("task", cx, is_box).await?;
        actor.click(&books, cx).await?;
        actor.wait(1_300, cx).await?;

        self.open_row("Assignments", cx).await?;
        actor.wait(1_300, cx).await?;
        let card = actor
            .named("Unit circle flash cards", cx)
            .await?
            .bounds
            .center();
        let over = actor.named("Quadratic equations quiz", cx).await?.bounds;
        actor.drag(card, over.center(), cx).await?;
        actor.wait(1_200, cx).await?;
        actor.click_on("Calendar", cx).await?;
        actor.wait(1_800, cx).await?;
        self.open_row("People", cx).await?;
        actor.wait(1_900, cx).await
    }

    async fn shows_maps(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let actor = self.actor;
        self.open_row("Study map.canvas", cx).await?;
        actor.wait(2_000, cx).await?;
        actor.click_on("Graph", cx).await?;
        actor.wait(2_400, cx).await?;
        let node = self.node("Mathematics/Derivatives.md", cx)?;
        actor.go(node, cx).await?;
        actor.wait(1_100, cx).await?;
        actor.scroll(-170., 1_200., cx).await?;
        actor.wait(1_000, cx).await?;
        actor
            .drag(node, node + point(px(150.), px(-50.)), cx)
            .await?;
        actor.wait(1_400, cx).await
    }

    /// Where the graph shows a note, as long as it shows all of them.
    fn node(&self, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Point<Pixels>> {
        let things = self.actor.things(cx)?;
        let is_graph =
            |thing: &&Thing| thing.role == Role::Group && thing.name.starts_with("Graph");
        let view = things
            .iter()
            .find(is_graph)
            .context("no graph shows")?
            .bounds;
        let workspace = self.workspace(cx)?;
        cx.update(|cx| {
            let pane = workspace.read(cx).pane().read(cx);
            let tab = pane
                .active_item()
                .and_then(|item| item.downcast::<GraphTab>())?;
            let tab = tab.read(cx);
            let nodes = tab.graph()?.nodes();
            let node = nodes.iter().position(|node| &*node.name == name)?;
            let places = tab.places();
            let edge = |of: fn(&Place) -> f32, pick: fn(f32, f32) -> f32| {
                places.iter().map(of).reduce(pick).map(f64::from)
            };
            let area = [
                edge(|place| place.x, f32::min)?,
                edge(|place| place.y, f32::min)?,
                edge(|place| place.x, f32::max)?,
                edge(|place| place.y, f32::max)?,
            ];
            let place = places.get(node)?;
            let camera = Camera::around(area, view, 1.);
            Some(view.origin + camera.shown((place.x.into(), place.y.into())))
        })
        .with_context(|| format!("the graph has no {name}"))
    }

    async fn searches(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let actor = self.actor;
        let is_view = |name: &'static str| {
            move |thing: &Thing| thing.role == Role::ListItem && thing.name == name
        };
        let search = actor.find("Search", cx, is_view("Search")).await?;
        actor.click(&search, cx).await?;
        actor.wait(600, cx).await?;
        actor.write("newton", cx).await?;
        actor.wait(1_500, cx).await?;
        actor.shortcut("p", cx)?;
        actor.wait(600, cx).await?;
        actor.write("dark", cx).await?;
        actor.wait(800, cx).await?;
        actor.write("\n", cx).await?;
        actor.wait(1_200, cx).await?;
        let files = actor.find("Files", cx, is_view("Files")).await?;
        actor.click(&files, cx).await?;
        actor.wait(600, cx).await
    }

    fn workspace(&self, cx: &mut AsyncApp) -> anyhow::Result<Entity<Workspace>> {
        let shell = self
            .window
            .read_with(cx, |shell, _| shell.workspace().cloned())?;
        shell.context("the vault is not open")
    }

    /// Goes through the whole list, one note after the other in the same tab, and then shows the
    /// numbers. The keys are those of the app: back to the files, one down, open.
    async fn opens_notes(&self, cx: &mut AsyncApp) -> anyhow::Result<String> {
        let actor = self.actor;
        let workspace = self.workspace(cx)?;
        actor.go(self.files(cx)?.center(), cx).await?;
        actor.scroll(TO_THE_BOTTOM, 2_600., cx).await?;
        actor.wait(500, cx).await?;
        let first = self.row(FIRST, cx).await?;
        actor.click(&first, cx).await?;
        actor.wait(900, cx).await?;

        let shown = |cx: &mut AsyncApp| {
            cx.update(|cx| {
                let pane = workspace.read(cx).pane().read(cx);
                pane.active_note()?;
                pane.active_path().cloned()
            })
        };
        let mut before = shown(cx);
        let mut opened = Vec::new();
        let started = Instant::now();
        for index in 1..study::notes_at_the_top() {
            actor.update(cx, |window, cx| {
                window.dispatch_action(Box::new(FocusSidebar), cx);
            })?;
            actor.tap("down", cx)?;
            let pressed = Instant::now();
            actor.tap("enter", cx)?;
            let now = loop {
                match shown(cx) {
                    Some(now) if Some(&now) != before.as_ref() => break now,
                    _ if pressed.elapsed() > PATIENCE => {
                        anyhow::bail!("no note came after {before:?}")
                    }
                    _ => actor.look(cx).await?,
                }
            };
            let drawn = actor.drawn_after(Instant::now(), cx).await?;
            opened.push((drawn - pressed).as_secs_f64() * 1_000.);
            before = Some(now);
            // The first ones go slowly enough to see what happens.
            actor
                .wait(280_u64.saturating_sub(index as u64 * 22).max(18), cx)
                .await?;
        }
        let live = Live {
            opened,
            time: started.elapsed().as_secs_f64() * 1_000.,
        };
        actor.wait(1_000, cx).await?;
        let report = report::write(self.measurement, &live, study::notes());
        fs::write(self.vault.join(REPORT), &report)?;
        self.open_row("Benchmark", cx).await?;
        actor.wait(2_600, cx).await?;
        actor.go(PAGE, cx).await?;
        actor.scroll(400., 1_100., cx).await?;
        actor.wait(3_500, cx).await?;
        Ok(report)
    }
}
