use std::collections::HashSet;

use editor::{
    BufferEvent, ChangeSet, EditorEvent,
    actions::{KeepPrimarySelection, Redo, SelectAll, Undo},
};
use gpui::{
    AnyElement, App, AppContext, Context, Edges, Entity, Focusable, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Styled, Subscription, Window, div, px,
};
use json_canvas::{Area, Change, Content, Edit, Side};
use ui::{Camera, ThemeContext};
use uuid::Uuid;
use vault::VaultPath;
use workspace::CardText;

use super::{
    CanvasTab,
    cards::{PADDING, text_zoom},
};

/// The size of a new card.
pub(super) const TEXT_CARD: (f64, f64) = (260., 120.);
const NOTE_CARD: (f64, f64) = (400., 400.);
/// How far a new card is from the one that is in its place.
const STEP_ASIDE: f64 = 20.;
const KEY_CONTEXT: &str = "Canvas";

/// The card whose text is being written.
pub(super) struct Writing {
    pub id: String,
    area: Area,
    view: Entity<CardText>,
    /// Whether the file had the card before.
    is_new: bool,
    /// Whether the text so far is a step of the undo, which later letters belong to.
    has_step: bool,
    _subscriptions: [Subscription; 2],
}

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    let [undo, redo, select_all] = match cx.platform_info().is_mac() {
        true => ["cmd-z", "cmd-shift-z", "cmd-a"],
        false => ["ctrl-z", "ctrl-shift-z", "ctrl-a"],
    };
    cx.bind_keys([
        KeyBinding::new(undo, Undo, context),
        KeyBinding::new(redo, Redo, context),
        KeyBinding::new(select_all, SelectAll, context),
    ]);
}

pub(super) fn new_id() -> String {
    let mut id = Uuid::new_v4().simple().to_string();
    id.truncate(16);
    id
}

impl CanvasTab {
    pub(super) fn may_edit(&self, cx: &App) -> bool {
        self.problem.is_none() && !self.document.read(cx).is_read_only()
    }

    /// Writes changes into the file as one step of the undo.
    pub(super) fn change(&mut self, changes: &[Change], cx: &mut Context<Self>) {
        self.write(changes, false, cx);
        self.follow(cx);
    }

    /// Whether the text of the file is another one now.
    pub(super) fn write(
        &mut self,
        changes: &[Change],
        joins_last: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.may_edit(cx) {
            return false;
        }
        let buffer = self.document.read(cx).buffer().clone();
        let text = buffer.read(cx).snapshot();
        let edits: Vec<Edit> = match json_canvas::edits(&text.to_string(), changes) {
            Ok(edits) => edits,
            Err(error) => {
                log::error!("a canvas cannot be changed: {error}");
                return false;
            }
        };
        if edits.is_empty() {
            return false;
        }
        let written = buffer.update(cx, |buffer, cx| match joins_last {
            true => {
                let changes = ChangeSet::new(&text, edits)?;
                buffer.amend(changes, cx)
            }
            false => buffer.edit(edits, cx),
        });
        if let Err(error) = written {
            log::error!("a canvas cannot be changed: {error}");
            return false;
        }
        true
    }

    pub(super) fn step(&mut self, is_back: bool, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        let buffer = self.document.read(cx).buffer().clone();
        buffer.update(cx, |buffer, cx| match is_back {
            true => buffer.undo(cx),
            false => buffer.redo(cx),
        });
        self.follow(cx);
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        let nodes = self.canvas.nodes.iter().map(|node| node.id.clone());
        self.selected = nodes.collect();
        self.active = None;
        cx.notify();
    }

    pub(super) fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let ids = std::mem::take(&mut self.selected).into_iter();
        let changes: Vec<_> = ids.map(|id| Change::Remove { id }).collect();
        self.change(&changes, cx);
    }

    /// The nodes that move together: those that are selected, and what is inside of their groups.
    pub(super) fn moving(&self, ids: &HashSet<String>) -> Vec<(usize, Area)> {
        let nodes = &self.canvas.nodes;
        let chosen = nodes.iter().filter(|node| ids.contains(&node.id));
        let groups = chosen.filter(|node| matches!(node.content, Content::Group { .. }));
        let groups: Vec<_> = groups.map(|group| group.area).collect();
        let is_inside = |area: &Area| {
            groups.iter().any(|group| {
                group.x <= area.x
                    && group.y <= area.y
                    && group.right() >= area.right()
                    && group.bottom() >= area.bottom()
            })
        };
        let moving = nodes.iter().enumerate();
        let moving = moving.filter(|(_, node)| ids.contains(&node.id) || is_inside(&node.area));
        moving.map(|(index, node)| (index, node.area)).collect()
    }

    /// Writes where nodes are now, after a drag changed it only on the screen.
    pub(super) fn keep_places(&mut self, nodes: &[(usize, Area)], cx: &mut Context<Self>) {
        let now = nodes.iter().filter_map(|(index, before)| {
            let node = self.canvas.nodes.get(*index)?;
            let change = Change::Place {
                id: node.id.clone(),
                area: node.area,
            };
            (node.area != *before).then_some(change)
        });
        let changes: Vec<_> = now.collect();
        self.change(&changes, cx);
    }

    pub(super) fn connect(
        &mut self,
        from: (usize, Side),
        to: (usize, Side),
        cx: &mut Context<Self>,
    ) {
        let end = |(node, side): (usize, Side)| (self.canvas.nodes[node].id.clone(), side);
        let id = new_id();
        let change = Change::Connect {
            id: id.clone(),
            from: end(from),
            to: end(to),
        };
        self.change(&[change], cx);
        self.selected = HashSet::from([id]);
    }

    pub(super) fn nudge(&mut self, (x, y): (f64, f64), cx: &mut Context<Self>) {
        let moving = self.moving(&self.selected);
        for (index, area) in &moving {
            let now = &mut self.canvas.nodes[*index].area;
            (now.x, now.y) = ((area.x + x).round(), (area.y + y).round());
        }
        self.keep_places(&moving, cx);
    }

    /// Adds a card with text at a place of the canvas, or in the middle of what shows, and writes in
    /// it. The file has it from the first letter on.
    pub(super) fn add_card(
        &mut self,
        at: Option<(f64, f64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_edit(cx) {
            return;
        }
        self.finish_writing(cx);
        let area = self.free_area(at, TEXT_CARD);
        self.start_writing(new_id(), area, "", true, window, cx);
    }

    /// Shows a file of the vault in a new card.
    pub fn add_file(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let id = new_id();
        let change = Change::AddFile {
            id: id.clone(),
            path: path.as_str().to_owned(),
            area: self.free_area(None, NOTE_CARD),
        };
        self.change(&[change], cx);
        self.selected = HashSet::from([id]);
    }

    fn free_area(&self, at: Option<(f64, f64)>, (width, height): (f64, f64)) -> Area {
        let middle = || self.shown_part().scene(self.view.center(), self.view);
        let (x, y) = at.unwrap_or_else(middle);
        let mut area = Area {
            x: (x - width / 2.).round(),
            y: (y - height / 2.).round(),
            width,
            height,
        };
        let nodes = &self.canvas.nodes;
        while nodes
            .iter()
            .any(|node| (node.area.x, node.area.y) == (area.x, area.y))
        {
            area.x += STEP_ASIDE;
            area.y += STEP_ASIDE;
        }
        area
    }

    /// Lets the person write in a card with text.
    pub(super) fn write_in(&mut self, node: usize, window: &mut Window, cx: &mut Context<Self>) {
        let node = &self.canvas.nodes[node];
        let Content::Text(text) = &node.content else {
            return;
        };
        if self.may_edit(cx) {
            let (id, text, area) = (node.id.clone(), text.clone(), node.area);
            self.finish_writing(cx);
            self.start_writing(id, area, &text, false, window, cx);
        }
    }

    fn start_writing(
        &mut self,
        id: String,
        area: Area,
        text: &str,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A canvas that shows whole would move with every card that is new.
        self.camera = Some(self.shown_part());
        let (vault, workspace) = (self.vault.clone(), self.workspace.clone());
        let from = self.path(cx).clone();
        let padding = Edges::default();
        let view =
            cx.new(|cx| CardText::for_writing(text, from, vault, workspace, padding, window, cx));
        let editor = view.read(cx).editor().clone();
        let buffer = editor.read(cx).buffer().clone();
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                this.keep_writing(cx);
            }),
            cx.subscribe(&editor, |this, editor, event, cx| {
                let is_this = |writing: &Writing| *writing.view.read(cx).editor() == editor;
                if *event == EditorEvent::Blurred && this.writing.as_ref().is_some_and(is_this) {
                    this.finish_writing(cx);
                }
            }),
        ];
        editor.focus_handle(cx).focus(window, cx);
        self.selected.clear();
        self.active = None;
        self.writing = Some(Writing {
            id,
            area,
            view,
            is_new,
            has_step: false,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// Puts the text into the file with each key, so that nothing is lost when the app ends.
    fn keep_writing(&mut self, cx: &mut Context<Self>) {
        let Some(writing) = &self.writing else {
            return;
        };
        let text = writing.text(cx);
        let id = writing.id.clone();
        let (area, has_step) = (writing.area, writing.has_step);
        // Someone else can have deleted the card, and the person goes on writing.
        let change = match self.file_has(&id, cx) {
            true => Change::Text { id, text },
            false => Change::AddText { id, text, area },
        };
        if self.write(&[change], has_step, cx)
            && let Some(writing) = &mut self.writing
        {
            writing.has_step = true;
        }
    }

    fn file_has(&self, id: &str, cx: &App) -> bool {
        let text = self.document.read(cx).buffer().read(cx).snapshot();
        let cards = json_canvas::cards(&text.to_string()).unwrap_or_default();
        cards.iter().any(|card| card.id == id)
    }

    pub(super) fn finish_writing(&mut self, cx: &mut Context<Self>) {
        self.finish_naming(cx);
        let Some(writing) = self.writing.take() else {
            return;
        };
        if writing.is_new && writing.text(cx).trim().is_empty() {
            let gone = Change::Remove { id: writing.id };
            self.write(&[gone], writing.has_step, cx);
        } else {
            self.selected = HashSet::from([writing.id]);
        }
        self.follow(cx);
        cx.notify();
    }

    /// The field over the card.
    pub(super) fn writing_field(
        &self,
        camera: Camera,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let writing = self.writing.as_ref()?;
        let node = self.canvas.nodes.iter().find(|node| node.id == writing.id);
        let area = node.map_or(writing.area, |node| node.area);
        let corner = camera.shown((area.x, area.y));
        let side = |side: f64| px((side * camera.zoom) as f32);
        let padding = PADDING.map(|side| px(side * camera.zoom as f32));
        writing.view.update(cx, |view, cx| {
            view.set_zoom(text_zoom(camera.zoom), padding, cx);
        });
        let colors = cx.theme().colors.clone();
        let field = div()
            .id("canvas-writing")
            .debug_selector(|| "canvas-writing".into())
            .absolute()
            .left(corner.x)
            .top(corner.y)
            .w(side(area.width))
            .h(side(area.height))
            .overflow_hidden()
            .rounded(px(10. * camera.zoom as f32).min(px(10.)))
            .border_1()
            .border_color(colors.accent)
            .bg(colors.background_elevated)
            .occlude()
            .capture_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                cx.stop_propagation();
                this.finish_writing(cx);
                this.focus.focus(window, cx);
            }))
            .child(writing.view.clone());
        Some(field.into_any_element())
    }
}

impl Writing {
    fn text(&self, cx: &App) -> String {
        let editor = self.view.read(cx).editor().read(cx);
        editor.snapshot().to_string()
    }
}
