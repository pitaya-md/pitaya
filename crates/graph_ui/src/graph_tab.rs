mod animation;
mod canvas;
mod local;
mod panel;
mod pointer;

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
    point, px,
};
use graph::{Filters, Graph, Layout, NodeKind, Place};
use language::{Text, tr};
use live_index::{LiveIndex, title};
use rustc_hash::FxHashMap;
use search::{CancelToken, Filter, PreparedFilter};
use serde_json::{Value, json};
use sync_ui::VaultSync;
use tags_ui::VaultTags;
use ui::{Camera, IconName, Label, TextFieldEvent, ThemeContext, Tone, ZOOM_STEP};
use vault::VaultPath;
use workspace::{
    AppStore, Item, ItemEvent, ItemKind, OpenItem, OpenVault, OpenVaultEvent, Workspace,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
};

use crate::{
    answer::{Answer, Key, Moment, Question, Shown, Source, key},
    options::Options,
};
use animation::{Animation, WARMTH};
use local::Local;
use panel::Panel;
use pointer::Gesture;

const CONTEXT: &str = "Graph";
/// How far one press of an arrow key moves the graph.
const KEY_STEP: Pixels = px(60.);
const ZOOMS: std::ops::RangeInclusive<f64> = 0.005..=8.;

/// What the last answer came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Versions {
    source: u64,
    /// Of the full text index, which only counts while something is searched.
    words: u64,
    filters: u64,
    /// Of what shows while the graph grows again.
    moment: u64,
}

struct Running {
    cancel: CancelToken,
    _task: Task<()>,
}

/// The graph of the whole vault, or of what is near one note.
///
/// Reading, filtering and each step of the forces run in the background, and only a render starts
/// them. So nothing runs while the tab is hidden, nor once the graph is still.
pub struct GraphTab {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    index: Entity<LiveIndex>,
    /// Unless it is true, nothing may tell the name of a file that is not here. Nothing while it is
    /// not known.
    sees_everything: Option<bool>,
    tags: Entity<VaultTags>,
    /// Nothing in the graph of the whole vault.
    local: Option<Local>,
    animation: Option<Animation>,
    options: Options,
    /// What the app keeps for the whole graph, which another window can change.
    saved: Option<Value>,
    search: Filter,
    panel: Panel,

    versions: Versions,
    answered: Option<Versions>,
    running: Option<Running>,
    whole: Option<Arc<Graph>>,
    shown: Option<Arc<Shown>>,
    /// The search of each group when the last question was asked, and the group of each node.
    searches: Vec<String>,
    groups: Arc<[Option<u32>]>,
    /// The searches of the last answer.
    prepared: Arc<[PreparedFilter]>,
    places: Arc<[Place]>,
    known: Arc<FxHashMap<Key, Place>>,
    /// Nothing while a step runs.
    layout: Option<Layout>,
    stepping: Option<Task<()>>,

    /// Nothing while all of the graph shows, however it grows.
    camera: Option<Camera>,
    view: Bounds<Pixels>,
    hovered: Option<usize>,
    /// The node that commands are about.
    chosen: Option<usize>,
    /// The nodes that a link joins with the one under the pointer.
    lit: Option<(usize, Arc<[bool]>)>,
    gesture: Option<Gesture>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl GraphTab {
    pub const ID: &'static str = "graph";
    pub(crate) const ICON: IconName = IconName::Network;

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Graph"), open).icon(Self::ICON)
    }

    pub(crate) fn local_kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new_local(request, window, cx))))
        };
        ItemKind::new(Self::LOCAL_ID, tr!("Local Graph"), open).icon(Self::ICON)
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let index = LiveIndex::of(&vault, cx);
        let sync = VaultSync::of(&vault, cx);
        let tags = VaultTags::of(&vault, cx);
        let sees_everything = sync.read(cx).sees_everything(cx);
        let words = vault.read(cx).search().clone();
        let saved = AppStore::graph(vault.read(cx).vault().location(), cx);
        let shared = Options::read(saved.clone().unwrap_or_default());
        let local = (*location.kind == *Self::LOCAL_ID).then(|| Local::read(&location.state));
        let options = match (&local, location.state.get("options")) {
            (None, _) => shared,
            (Some(_), None) => shared.for_local(),
            (Some(_), Some(own)) => Options::read(own.clone()),
        };
        let panel = Panel::new(&options, window, cx);
        let corner = serde_json::from_value(location.state["corner"].clone()).ok();
        let camera = corner.zip(location.state["zoom"].as_f64());
        let camera = camera.filter(|(_, zoom)| ZOOMS.contains(zoom));
        Self {
            _subscriptions: vec![
                cx.observe(&index, |this, _, cx| this.source_changed(cx)),
                cx.observe(&sync, |this, sync, cx| {
                    let sees_everything = sync.read(cx).sees_everything(cx);
                    if this.sees_everything != sees_everything {
                        this.sees_everything = sees_everything;
                        this.start_again(cx);
                    }
                }),
                cx.observe(&tags, |_, _, cx| cx.notify()),
                cx.observe(&words, |this, _, cx| {
                    if !this.search.is_empty() || !this.options.groups.is_empty() {
                        this.versions.words += 1;
                        cx.notify();
                    }
                }),
                cx.subscribe(&vault, |this, _, event, cx| {
                    this.follow_file(event, cx);
                    if let OpenVaultEvent::FilesChanged | OpenVaultEvent::ExclusionsChanged = event
                    {
                        this.source_changed(cx);
                    }
                }),
                cx.subscribe(panel.search(), |this, field, event, cx| {
                    if matches!(event, TextFieldEvent::Changed) {
                        let search = field.read(cx).text(cx);
                        this.change(cx, |options| options.search = search);
                    }
                }),
                cx.observe_global::<AppStore>(Self::follow_saved),
            ],
            vault,
            workspace,
            index,
            sees_everything,
            tags,
            local,
            animation: None,
            search: Filter::parse(&options.search).unwrap_or_default(),
            options,
            saved,
            panel,
            versions: Versions::default(),
            answered: None,
            running: None,
            whole: None,
            shown: None,
            searches: Vec::new(),
            groups: Arc::default(),
            prepared: Arc::default(),
            places: Arc::default(),
            known: Arc::default(),
            layout: None,
            stepping: None,
            camera: camera.map(|(corner, zoom)| Camera { corner, zoom }),
            view: Bounds::default(),
            hovered: None,
            chosen: None,
            lit: None,
            gesture: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Shows the graph another way, and the next time too. A search that cannot work leaves what
    /// shows, and the panel says why.
    pub fn set_options(&mut self, options: Options, cx: &mut Context<Self>) {
        if self.options == options {
            return;
        }
        self.apply(options, cx);
        if self.local.is_some() {
            return cx.emit(ItemEvent::Moved);
        }
        self.saved = self.options.write();
        let root = self.vault.read(cx).vault().location().to_owned();
        AppStore::set_graph(&root, self.saved.clone(), cx);
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Options)) {
        let mut options = self.options.clone();
        change(&mut options);
        self.set_options(options, cx);
    }

    fn apply(&mut self, options: Options, cx: &mut Context<Self>) {
        let is_same = self.options.asks_the_same(&options);
        self.options = options;
        if !is_same {
            if let Ok(search) = Filter::parse(&self.options.search) {
                self.search = search;
            }
            self.filters_changed(cx);
        }
        cx.notify();
    }

    fn follow_saved(&mut self, cx: &mut Context<Self>) {
        if self.local.is_some() {
            return;
        }
        let saved = AppStore::graph(self.vault.read(cx).vault().location(), cx);
        if self.saved != saved {
            self.saved.clone_from(&saved);
            self.apply(Options::read(saved.unwrap_or_default()), cx);
        }
    }

    /// What shows now.
    pub fn graph(&self) -> Option<&Graph> {
        Some(&self.shown.as_ref()?.graph)
    }

    /// The group that gives a node its color, by its place in the options.
    pub fn group(&self, node: usize) -> Option<usize> {
        Some((*self.groups.get(node)?)? as usize)
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// Whether everything shows and nothing moves.
    ///
    /// New forces only reach the layout in the next render.
    pub fn is_still(&self) -> bool {
        self.answered == Some(self.versions)
            && self.animation.is_none()
            && self.stepping.is_none()
            && self.layout.as_ref().is_none_or(Layout::is_settled)
    }

    fn source_changed(&mut self, cx: &mut Context<Self>) {
        self.versions.source += 1;
        cx.notify();
    }

    /// Takes everything from the screen at once, which can have names that this person may not see
    /// any more.
    fn start_again(&mut self, cx: &mut Context<Self>) {
        (self.running, self.stepping, self.layout) = (None, None, None);
        (self.whole, self.shown, self.places) = (None, None, Arc::default());
        (self.groups, self.known) = (Arc::default(), Arc::default());
        self.prepared = Arc::default();
        self.animation = None;
        self.let_go();
        self.source_changed(cx);
    }

    fn let_go(&mut self) {
        (self.hovered, self.chosen, self.lit) = (None, None, None);
        if let Some(Gesture::Node { .. }) = self.gesture {
            self.gesture = None;
        }
    }

    fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.versions.filters += 1;
        // The source did not change, so there is no need to wait for an answer that is old already.
        if let Some(running) = self.running.take() {
            running.cancel.cancel();
        }
        cx.notify();
    }

    fn question(&self, cx: &App) -> Option<Question> {
        let vault = self.vault.read(cx);
        let source = Source {
            vault: vault.vault().clone(),
            files: vault.files().clone(),
            exclusions: vault.exclusions().clone(),
            notes: self.index.read(cx).snapshot()?.clone(),
            words: vault.search().read(cx).snapshot().clone(),
            sees_everything: self.sees_everything == Some(true),
        };
        // A group with a search that cannot be read has no files.
        let groups = self.options.groups.iter();
        let groups = groups.map(|group| Filter::parse(&group.search).unwrap_or_default());
        let is_read = self.answered.map(|answered| answered.source) == Some(self.versions.source);
        let moment = self.animation.as_ref().map(|animation| {
            let is_current = self.answered.is_some_and(|answered| {
                let moment = answered.moment;
                answered
                    == Versions {
                        moment,
                        ..self.versions
                    }
            });
            Moment {
                timeline: animation.timeline.clone().filter(|_| is_current),
                part: animation.part,
            }
        });
        Some(Question {
            source,
            whole: self.whole.clone().filter(|_| is_read),
            search: self.search.clone(),
            groups: groups.collect(),
            prepared: self.prepared.clone(),
            filters: Filters {
                search: None,
                tags: self.options.tags,
                attachments: self.options.attachments,
                missing: !self.options.existing_only,
                orphans: self.options.orphans,
                around: None,
            },
            local: self.local.as_ref().map(Local::question),
            moment,
            forces: self.options.forces(),
            shown: self.shown.clone(),
            places: self.places.clone(),
            known: self.known.clone(),
        })
    }

    /// Asks again when something changed since the last answer.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.running.is_some() || self.answered == Some(self.versions) {
            return;
        }
        // Each answer would throw away the step that runs, and a growing graph has many of them.
        if self.animation.is_some() && self.stepping.is_some() {
            return;
        }
        let Some(question) = self.question(cx) else {
            return;
        };
        let versions = self.versions;
        let groups = self.options.groups.iter();
        let searches: Vec<_> = groups.map(|group| group.search.clone()).collect();
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let answer = cx.background_spawn(async move { question.answer(&token) });
        let task = cx.spawn(async move |this, cx| {
            // A cancelled question has another one after it.
            if let Ok(answer) = answer.await {
                this.update(cx, |this, cx| this.take(answer, versions, searches, cx))
                    .ok();
            }
        });
        self.running = Some(Running {
            cancel,
            _task: task,
        });
    }

    fn take(
        &mut self,
        mut answer: Answer,
        versions: Versions,
        searches: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.running = None;
        self.answered = Some(versions);
        self.whole = Some(answer.whole);
        (self.groups, self.searches) = (answer.groups, searches);
        self.prepared = answer.prepared;
        if let Some(animation) = &mut self.animation {
            animation.timeline = answer.timeline;
            if let Some(change) = &mut answer.change {
                change.layout.warm(WARMTH);
            }
        }
        if let Some(mut change) = answer.change {
            if let Some(layout) = &self.layout {
                change.layout.warm(layout.warmth());
            }
            let chosen = self.chosen.and_then(|node| {
                let node = key(self.graph()?.nodes().get(node)?);
                let mut nodes = change.shown.graph.nodes().iter();
                nodes.position(|other| (other.kind, &other.name) == (node.0, &node.1))
            });
            self.let_go();
            self.chosen = chosen;
            self.stepping = None;
            self.places = change.layout.places().into();
            self.known = match self.animation {
                // A file that comes back later begins beside what it links to.
                Some(_) => Arc::default(),
                None => change.known,
            };
            self.layout = Some(change.layout);
            self.shown = Some(change.shown);
        }
        cx.notify();
    }

    /// Moves the nodes once. The render that follows asks for the next step, so there is never more
    /// than one for each frame.
    fn step(&mut self, cx: &mut Context<Self>) {
        // The new layout starts from where the nodes are now.
        if self.running.is_some() {
            return;
        }
        let held = self.held();
        let forces = self.options.forces();
        let Some(layout) = &mut self.layout else {
            return;
        };
        layout.hold(held);
        layout.set_forces(forces);
        if layout.is_settled() {
            return;
        }
        let Some(mut layout) = self.layout.take() else {
            return;
        };
        let at_once = held.is_none() && self.animation.is_none() && cx.reduce_motion();
        let step = cx.background_spawn(async move {
            layout.step();
            while at_once && !layout.is_settled() {
                layout.step();
            }
            let places = Arc::from(layout.places());
            (layout, places)
        });
        self.stepping = Some(cx.spawn(async move |this, cx| {
            let (layout, places) = step.await;
            this.update(cx, |this, cx| {
                this.stepping = None;
                this.layout = Some(layout);
                this.places = places;
                cx.notify();
            })
            .ok();
        }));
    }

    /// All of the graph, unless the person looks at a part of it.
    fn shown_part(&self) -> Camera {
        self.camera.unwrap_or_else(|| {
            let mut places = self.places.iter();
            let Some(first) = places.next() else {
                return Camera::centered(self.view);
            };
            let start = [first.x, first.y, first.x, first.y];
            let area = places.fold(start, |[left, top, right, bottom], place| {
                [
                    left.min(place.x),
                    top.min(place.y),
                    right.max(place.x),
                    bottom.max(place.y),
                ]
            });
            Camera::around(area.map(f64::from), self.view, 1.)
        })
    }

    fn look(&mut self, camera: Option<Camera>, cx: &mut Context<Self>) {
        self.camera = camera;
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f64, fixed: Option<gpui::Point<Pixels>>, cx: &mut Context<Self>) {
        let camera = self.shown_part();
        let fixed = fixed.unwrap_or_else(|| self.view.center());
        let zoom = (camera.zoom * factor).clamp(*ZOOMS.start(), *ZOOMS.end());
        self.look(Some(camera.zoomed_to(zoom, fixed, self.view)), cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The keys that a field of the options does not use come here too.
        if !self.focus.is_focused(window) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return;
        }
        let far = match modifiers.shift {
            true => KEY_STEP * 4.,
            false => KEY_STEP,
        };
        let by = match event.keystroke.key.as_str() {
            "left" => point(far, px(0.)),
            "right" => point(-far, px(0.)),
            "up" => point(px(0.), far),
            "down" => point(px(0.), -far),
            "+" | "=" => {
                self.zoom_by(ZOOM_STEP, None, cx);
                return cx.stop_propagation();
            }
            "-" | "_" => {
                self.zoom_by(1. / ZOOM_STEP, None, cx);
                return cx.stop_propagation();
            }
            "enter" if let Some(node) = self.chosen => {
                self.open(node, false, window, cx);
                return cx.stop_propagation();
            }
            "escape" if self.chosen.take().is_some() => {
                cx.notify();
                return cx.stop_propagation();
            }
            _ => return,
        };
        self.look(Some(self.shown_part().moved(by)), cx);
        cx.stop_propagation();
    }

    fn file(&self, node: usize) -> Option<VaultPath> {
        let node = self.graph()?.nodes().get(node)?;
        match node.kind {
            NodeKind::Note | NodeKind::Attachment => VaultPath::parse(&node.name).ok(),
            NodeKind::Tag | NodeKind::Missing => None,
        }
    }

    fn spoken_name(&self) -> String {
        let (nodes, links) = self
            .graph()
            .map_or((0, 0), |graph| (graph.nodes().len(), graph.links().len()));
        tr!("Graph, {nodes} nodes, {links} links")
    }

    /// Why there is no graph, once that is known.
    fn empty_text(&self) -> Option<Text> {
        if self.answered != Some(self.versions) || !self.graph()?.nodes().is_empty() {
            return None;
        }
        Some(match &self.local {
            Some(Local { note: None, .. }) => tr!("Open a note to see its links"),
            Some(_) => tr!("This note is one of the excluded files, so it has no graph"),
            None if self.search.is_empty() => tr!("No notes to show"),
            None => tr!("No files match the filter"),
        })
    }
}

/// What a node is called on the screen.
fn label(node: &graph::Node) -> SharedString {
    match node.kind {
        NodeKind::Note | NodeKind::Attachment => match VaultPath::parse(&node.name) {
            Ok(path) => title(&path).to_owned().into(),
            Err(_) => node.name.clone().into(),
        },
        NodeKind::Tag => format!("#{}", node.name).into(),
        NodeKind::Missing => node.name.clone().into(),
    }
}

impl EventEmitter<ItemEvent> for GraphTab {}

impl Focusable for GraphTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for GraphTab {
    fn title(&self, _: &App) -> SharedString {
        match &self.local {
            None => tr!("Graph").into(),
            Some(Local { note: None, .. }) => tr!("Local Graph").into(),
            Some(Local {
                note: Some(note), ..
            }) => tr!("Graph of {note}", note = title(note)).into(),
        }
    }

    fn state(&self, _: &App) -> Value {
        let mut state = serde_json::Map::new();
        if let Some(Camera { corner, zoom }) = self.camera {
            state.extend([
                ("corner".to_owned(), json!(corner)),
                ("zoom".to_owned(), json!(zoom)),
            ]);
        }
        if let Some(local) = &self.local {
            state.extend([
                (
                    "note".to_owned(),
                    json!(local.note.as_ref().map(VaultPath::as_str)),
                ),
                ("links".to_owned(), json!(local.links)),
                ("options".to_owned(), json!(self.options)),
            ]);
        }
        match state.is_empty() {
            true => Value::Null,
            false => state.into(),
        }
    }

    fn chosen_file(&self, _: &App) -> Option<VaultPath> {
        self.file(self.chosen?)
    }
}

impl Render for GraphTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_options(window, cx);
        self.advance_animation(window, cx);
        self.refresh(cx);
        self.step(cx);
        let empty = self.empty_text().map(|text| {
            let text = Label::new(text).tone(Tone::Muted);
            let middle = div().absolute().inset_0().flex();
            middle.items_center().justify_center().child(text)
        });
        div()
            .id("graph")
            .role(Role::Group)
            .aria_label(self.spoken_name())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().colors.background)
            .on_key_down(cx.listener(Self::on_key))
            .on_action(
                cx.listener(|this, _: &IncreaseFontSize, _, cx| this.zoom_by(ZOOM_STEP, None, cx)),
            )
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.zoom_by(1. / ZOOM_STEP, None, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| this.look(None, cx)))
            .child(self.canvas(cx))
            .children(empty)
            .children(self.render_animation(cx))
            .child(self.render_panel(cx))
    }
}
