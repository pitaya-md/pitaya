mod cards;
mod edit;
mod page;
mod paint;
mod pointer;
mod style;

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    time::Duration,
};

use editor::{
    Version,
    actions::{Redo, SelectAll, Undo},
};
use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render,
    SharedString, Styled, Subscription, Task, WeakEntity, Window, div, point, px,
};
use json_canvas::{Canvas, Content};
use language::tr;
use serde_json::{Value, json};
use thumbnails::Thumbnails;
use ui::{Button, ButtonVariant, Camera, IconName, Label, ThemeContext, Tone, ZOOM_STEP};
use vault::VaultPath;
use workspace::{
    Document, Flushed, Item, ItemEvent, ItemKind, OpenItem, OpenVault, OpenVaultEvent, Workspace,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
    note_title,
};

use self::{cards::Card, edit::Writing, pointer::Gesture, style::Naming};
use crate::note_choice::NoteChoice;

pub(crate) use edit::bind_keys;

const ZOOMS: std::ops::RangeInclusive<f64> = 0.02..=4.;
const LARGEST_AT_FIRST: f64 = 1.;
const KEY_STEP: Pixels = px(60.);
/// How far an arrow key moves what is selected.
const NUDGE: f64 = 10.;
const MOST_PICTURE_BYTES: usize = 192 * 1024 * 1024;
/// How long the file has to stay the same before the tab follows it.
const PAUSE: Duration = Duration::from_millis(150);

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this tab has no file"))]
struct NoFile;

/// A canvas file in a tab.
pub struct CanvasTab {
    document: Entity<Document>,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    canvas: Canvas,
    /// The text that the canvas was read from.
    version: Option<Version>,
    /// Why the file cannot be shown.
    problem: Option<String>,
    following: Option<Task<()>>,

    /// `None` while all of the canvas shows, also when the window gets another size.
    camera: Option<Camera>,
    view: Bounds<Pixels>,
    /// A node to go to once the size of the view is known.
    wanted: Option<String>,
    gesture: Option<Gesture>,
    hovered: Option<pointer::Hit>,
    /// The card whose text can be scrolled and selected.
    active: Option<String>,
    /// The ids of nodes and arrows.
    selected: HashSet<String>,
    writing: Option<Writing>,
    naming: Option<Naming>,
    /// The file after the last color from the picker, which tells every color on the way.
    picked: Option<Version>,

    /// What the cards near the view show, by the id of the node.
    cards: HashMap<String, Card>,
    /// Grows with every render, to tell which cards were in view last.
    now: u64,
    pictures: Entity<Thumbnails>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 4],
}

impl CanvasTab {
    pub const ID: &'static str = "canvas";

    pub(crate) fn kind() -> ItemKind {
        let kind = ItemKind::new(Self::ID, tr!("Canvas"), |request: OpenItem, _, cx| {
            let Some(path) = request.location.path.clone() else {
                return Task::ready(Err(NoFile.into()));
            };
            let vault = request.vault.clone();
            let document = vault.update(cx, |vault, cx| vault.open_document(&path, cx));
            cx.spawn(async move |cx| {
                let document = document.await?;
                Ok(cx.update(|cx| cx.new(|cx| Self::new(document, request, cx))))
            })
        });
        kind.icon(IconName::LayoutTemplate).opens(is_canvas)
    }

    fn new(document: Entity<Document>, request: OpenItem, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let buffer = document.read(cx).buffer().clone();
        let pictures = cx.new(|cx| Thumbnails::new(MOST_PICTURE_BYTES, cx));
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, _, cx| this.follow_soon(cx)),
            cx.observe(&document, |_, _, cx| cx.emit(ItemEvent::Changed)),
            cx.observe(&pictures, |_, _, cx| cx.notify()),
            cx.subscribe(&vault, |this, _, event, cx| {
                if let OpenVaultEvent::FilesChanged = event {
                    this.follow_files(cx);
                }
            }),
        ];
        let corner = serde_json::from_value(location.state["corner"].clone()).ok();
        let camera = corner.zip(location.state["zoom"].as_f64());
        let camera = camera.filter(|(_, zoom)| ZOOMS.contains(zoom));
        let mut this = Self {
            document,
            vault,
            workspace,
            canvas: Canvas::default(),
            version: None,
            problem: None,
            following: None,
            camera: camera.map(|(corner, zoom)| Camera { corner, zoom }),
            view: Bounds::default(),
            wanted: None,
            gesture: None,
            hovered: None,
            active: None,
            selected: HashSet::new(),
            writing: None,
            naming: None,
            picked: None,
            cards: HashMap::new(),
            now: 0,
            pictures,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Why the file cannot be shown.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The text of a card that is near the view. `None` until it was read, and for a card without.
    pub fn card_text(&self, id: &str) -> Option<&str> {
        self.cards.get(id)?.text()
    }

    /// The card whose text can be scrolled and selected.
    pub fn active_card(&self) -> Option<&str> {
        self.active.as_deref()
    }

    fn path<'a>(&self, cx: &'a App) -> &'a VaultPath {
        self.document.read(cx).path()
    }

    fn follow_soon(&mut self, cx: &mut Context<Self>) {
        self.following = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| {
                this.following = None;
                this.follow(cx);
            })
            .ok();
        }));
    }

    /// Shows what the file has now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let text = self.document.read(cx).buffer().read(cx).snapshot();
        if self.version.replace(text.version()) == Some(text.version()) {
            return;
        }
        match text.to_string().parse() {
            Ok(canvas) => {
                self.canvas = canvas;
                self.problem = None;
            }
            Err(error) => {
                self.canvas = Canvas::default();
                self.problem = Some(error.to_string());
            }
        }
        (self.hovered, self.gesture) = (None, None);
        let nodes = self.canvas.nodes.iter();
        let contents: HashMap<_, _> = nodes.map(|node| (&node.id, &node.content)).collect();
        self.cards
            .retain(|id, card| contents.get(id).is_some_and(|content| card.shows(content)));
        self.active = self.active.take().filter(|id| contents.contains_key(id));
        let edges = self.canvas.edges.iter().map(|edge| &edge.id);
        let ids: HashSet<_> = contents.keys().copied().chain(edges).collect();
        self.selected.retain(|id| ids.contains(id));
        self.naming = self.naming.take().filter(|naming| ids.contains(&naming.id));
        cx.emit(ItemEvent::Changed);
        cx.notify();
    }

    /// The part of the canvas that shows now.
    fn shown_part(&self) -> Camera {
        self.camera.unwrap_or_else(|| {
            let bounds = self.canvas.bounds();
            bounds.map_or_else(
                || Camera::centered(self.view),
                |bounds| Camera::around(bounds, self.view, LARGEST_AT_FIRST),
            )
        })
    }

    fn look(&mut self, camera: Option<Camera>, cx: &mut Context<Self>) {
        self.camera = camera;
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    /// Shows one node in the middle, and its text can be scrolled and selected.
    fn go_to(&mut self, id: String, cx: &mut Context<Self>) {
        if self.view.size.width <= px(0.) {
            self.wanted = Some(id);
            return;
        }
        let Some(node) = self.canvas.nodes.iter().find(|node| node.id == id) else {
            return;
        };
        let camera = Camera::around(node.area.sides(), self.view, LARGEST_AT_FIRST);
        self.selected = HashSet::from([id.clone()]);
        self.active = Some(id);
        self.look(Some(camera), cx);
    }

    fn zoom_by(&mut self, factor: f64, fixed: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let camera = self.shown_part();
        let fixed = fixed.unwrap_or_else(|| self.view.center());
        // A canvas that shows whole can be smaller than the zoom goes by hand.
        let least = ZOOMS.start().min(camera.zoom);
        let zoom = (camera.zoom * factor).clamp(least, *ZOOMS.end());
        self.look(Some(camera.zoomed_to(zoom, fixed, self.view)), cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.step_out(cx) {
            self.focus.focus(window, cx);
            cx.notify();
            return cx.stop_propagation();
        }
        // The keys that the text of a card does not use come here too.
        if !self.focus.is_focused(window) {
            return;
        }
        if self.on_edit_key(key, modifiers.shift, window, cx) {
            return cx.stop_propagation();
        }
        let far = match modifiers.shift {
            true => KEY_STEP * 4.,
            false => KEY_STEP,
        };
        let by = match key {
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
            _ => return,
        };
        self.look(Some(self.shown_part().moved(by)), cx);
        cx.stop_propagation();
    }

    /// Leaves what the person is in the middle of, one thing at a time.
    fn step_out(&mut self, cx: &mut Context<Self>) -> bool {
        if self.naming.take().is_some() {
            return true;
        }
        if self.writing.is_some() {
            self.finish_writing(cx);
            return true;
        }
        if self.give_up_drag() || self.active.take().is_some() {
            return true;
        }
        !std::mem::take(&mut self.selected).is_empty()
    }

    /// Whether the key did something with what is selected.
    fn on_edit_key(
        &mut self,
        key: &str,
        is_far: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected.is_empty() || !self.may_edit(cx) {
            return false;
        }
        let far = if is_far { NUDGE * 10. } else { NUDGE };
        match key {
            "left" => self.nudge((-far, 0.), cx),
            "right" => self.nudge((far, 0.), cx),
            "up" => self.nudge((0., -far), cx),
            "down" => self.nudge((0., far), cx),
            "backspace" | "delete" => self.remove_selected(cx),
            "enter" => match (self.chosen_node(), self.chosen_edge()) {
                (Some(node), _) => self.open_or_write(node, false, window, cx),
                (None, Some(edge)) => self.name_edge(edge, window, cx),
                (None, None) => return false,
            },
            _ => return false,
        }
        true
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let zoom = self.shown_part().zoom;
        let zoom = SharedString::from(format!("{}%", (zoom * 100.).round()));
        let nodes = self.canvas.nodes.iter();
        let count = nodes.filter(|node| !matches!(node.content, Content::Group { .. }));
        let count = count.count();
        let count = tr!(count, one: "{count} card", other: "{count} cards");
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .children(self.may_edit(cx).then(|| self.tools(cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .px(px(8.))
                    .child(Label::new(count).tone(Tone::Muted)),
            )
            .child(
                Button::icon_only("canvas-smaller", IconName::Minus, tr!("Zoom Out"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, None, cx))),
            )
            .child(
                Button::new("canvas-zoom", zoom)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| this.look(None, cx))),
            )
            .child(
                Button::icon_only("canvas-larger", IconName::Plus, tr!("Zoom In"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
            )
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let add = Button::new("canvas-add-card", tr!("Add Card"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, window, cx| this.add_card(None, window, cx)));
        let add_note = Button::new("canvas-add-note", tr!("Add Note…"))
            .icon(IconName::Note)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, window, cx| {
                // The focus comes back here when the list closes.
                this.focus.focus(window, cx);
                let (tab, workspace) = (cx.weak_entity(), this.workspace.clone());
                window.defer(cx, move |window, cx| {
                    let choose = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                        NoteChoice::open(tab, workspace, window, cx);
                    };
                    workspace.update(cx, choose).ok();
                });
            }));
        let delete = Button::icon_only("canvas-delete", IconName::Trash, tr!("Delete"))
            .disabled(self.selected.is_empty())
            .on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx)));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .child(add)
            .child(add_note)
            .children(self.style_tools(cx))
            .child(delete)
    }

    fn unshown(&self, problem: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(Label::new(tr!("This canvas cannot be shown")))
            .child(Label::new(problem.to_owned()).tone(Tone::Muted))
            .child(
                Button::new("canvas-elsewhere", tr!("Open in Default App"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let vault = this.vault.read(cx).vault();
                        cx.open_with_system(&vault.location_of(this.path(cx)));
                    })),
            )
    }
}

fn is_canvas(path: &VaultPath) -> bool {
    let extension = path.split_extension().1;
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("canvas"))
}

impl EventEmitter<ItemEvent> for CanvasTab {}

impl Focusable for CanvasTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for CanvasTab {
    fn title(&self, cx: &App) -> SharedString {
        note_title(self.path(cx)).to_owned().into()
    }

    fn state(&self, _: &App) -> Value {
        match self.camera {
            Some(Camera { corner, zoom }) => json!({ "corner": corner, "zoom": zoom }),
            None => Value::Null,
        }
    }

    fn show_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let text = self.document.read(cx).buffer().read(cx).snapshot();
        let cards = json_canvas::cards(&text.to_string()).unwrap_or_default();
        let mut cards = cards.into_iter();
        if let Some(card) = cards.find(|card| card.range.contains(&range.start)) {
            self.go_to(card.id, cx);
        }
    }

    fn has_problem(&self, cx: &App) -> bool {
        self.document.read(cx).problem().is_some()
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.document.read(cx).is_unsaved(cx)
    }

    fn source(&self, _: &App) -> Option<EntityId> {
        Some(self.document.entity_id())
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.document.update(cx, |document, cx| document.flush(cx))
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.vault
            .update(cx, |vault, _| vault.leave_to_draft(&self.document));
    }
}

impl Render for CanvasTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bar, body) = match self.problem.clone() {
            Some(problem) => (None, self.unshown(&problem, cx).into_any_element()),
            None => (Some(self.bar(cx)), self.page(window, cx).into_any_element()),
        };
        div()
            .key_context("Canvas")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .on_action(
                cx.listener(|this, _: &IncreaseFontSize, _, cx| this.zoom_by(ZOOM_STEP, None, cx)),
            )
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.zoom_by(1. / ZOOM_STEP, None, cx);
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| this.look(None, cx)))
            .children(bar)
            .child(div().flex_1().min_h_0().child(body))
    }
}
