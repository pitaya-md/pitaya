//! The canvas on which the user changes a drawing of a note.
//!
//! The note keeps the drawing. Each finished change goes into its text at once, and a change of the
//! text from elsewhere shows here.

mod bar;
mod cropping;
mod dialog;
mod edits;
mod linking;
mod naming;
mod note;
mod pictures;
mod pointer;
mod told;
mod writing;

use std::{collections::HashSet, time::Duration};

use drawing::{Figure, Sheet, Style};
use editor::{
    BufferEvent,
    actions::{Redo, SelectAll, Undo},
};
use gpui::{
    App, Bounds, Context, CursorStyle, Entity, EntityId, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, Modifiers, MouseButton,
    MouseMoveEvent, MouseUpEvent, OperatingSystem, ParentElement, PathBuilder, PinchEvent, Pixels,
    Point, Render, Rgba, Role, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, WeakEntity, Window, canvas, div, prelude::FluentBuilder, px,
};
use language::{Text, tr};
use serde_json::{Value, json};
use ui::{Camera, IconName, Label, ThemeContext, Tone, ZOOM_STEP, dialog_radius};
use workspace::{
    Command, Commands, Document, Flushed, IdTaken, Item, ItemEvent, ItemKind, ItemKinds, MenuName,
    OpenVault, Workspace,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
};

use cropping::Cropping;
pub(crate) use dialog::DrawingDialog;
pub(crate) use linking::LinkFollowed;
use linking::Linking;
use naming::Naming;
pub(crate) use note::{Copy, insert_drawing, open_board, show_board};
use pointer::Gesture;
use told::Told;
use writing::Writing;

use crate::layer::{Layer, Of, Shot};

const BOARD: &str = "DrawingBoard";
/// Where the state of a tab, and a link into it, say which drawing it is.
const DRAWING: &str = "drawingId";
const NTH: &str = "nth";
const GONE: Text = tr!("This drawing is not in the note any more");
const MOST_STEPS_BACK: usize = 200;
/// How long the text of the note has to stay the same before the board follows it.
const PAUSE: Duration = Duration::from_millis(150);
const HANDLE: Pixels = px(8.);
/// Room for wide lines and arrowheads around the elements that change.
const AROUND_CHANGES: f64 = 60.;
const LINE_HEIGHT: Pixels = px(20.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Select,
    Hand,
    Figure(Figure),
    Freehand,
    Text,
    Frame,
    Eraser,
}

impl Tool {
    /// Whether it leaves the drawing as it is.
    fn only_looks(self) -> bool {
        matches!(self, Self::Select | Self::Hand)
    }
}

/// The board of one drawing, in a tab.
pub struct DrawingBoard {
    document: Entity<Document>,
    vault: WeakEntity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    /// The drawing that shows. `None` when the note has none.
    copy: Option<Copy>,
    /// The JSON in the note as the board knows it.
    content: String,
    sheet: Sheet,
    sheet_version: u64,
    /// The drawing with what the pointer is doing.
    draft: Option<Sheet>,
    draft_version: u64,
    undo: Vec<Sheet>,
    redo: Vec<Sheet>,
    selected: HashSet<String>,
    /// What changed last, until the picture of everything has it.
    settling: HashSet<String>,
    problem: Option<SharedString>,
    tool: Tool,
    style: Style,
    camera: Option<Camera>,
    view: Bounds<Pixels>,
    pointer: (f64, f64),
    gesture: Option<Gesture>,
    /// Whether the last press was on the canvas, and not on the bars over it.
    pressed_canvas: bool,
    /// Its lower corners are those of a dialog.
    pub(crate) is_in_dialog: bool,
    writing: Option<Writing>,
    linking: Option<Linking>,
    naming: Option<Naming>,
    cropping: Option<Cropping>,
    /// Asks how large the picture is that will be cropped.
    measuring: Option<Task<()>>,
    /// The locked element that the menu is about.
    locked: Option<String>,
    /// The line and the place of its corner that the menu is about.
    corner: Option<(String, (f64, f64))>,
    /// Only there while a screen reader is.
    told: Option<Told>,
    rest: Layer,
    active: Layer,
    fonts: HashSet<String>,
    following: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

pub(crate) fn init(cx: &mut App) -> Result<(), IdTaken> {
    let kind = ItemKind::new(DrawingBoard::KIND, tr!("Drawing"), |request, _, cx| {
        let Some(path) = request.location.path.clone() else {
            return Task::ready(Err(NoNote.into()));
        };
        let vault = request.vault.clone();
        let document = vault.update(cx, |vault, cx| vault.open_document(&path, cx));
        cx.spawn(async move |cx| {
            let document = document.await?;
            let (state, workspace) = (request.location.state, request.workspace);
            Ok(cx.update(|cx| {
                gpui::AppContext::new(cx, |cx| {
                    DrawingBoard::new(document, vault.downgrade(), workspace, &state, cx)
                })
            }))
        })
    });
    ItemKinds::add(kind.icon(IconName::PencilLine), cx)?;
    let context = Some(BOARD);
    let is_mac = cx.platform_info().os == OperatingSystem::Mac;
    let [undo, redo, select_all] = if is_mac {
        ["cmd-z", "cmd-shift-z", "cmd-a"]
    } else {
        ["ctrl-z", "ctrl-shift-z", "ctrl-a"]
    };
    cx.bind_keys([
        KeyBinding::new(undo, Undo, context),
        KeyBinding::new(redo, Redo, context),
        KeyBinding::new(select_all, SelectAll, context),
    ]);
    edits::bind_keys(is_mac, context, cx);
    let insert = Command::in_workspace("format.drawing", tr!("Drawing"), insert_drawing);
    let insert = insert.menu(MenuName::Format, 3).submenu(tr!("Insert"));
    Commands::register(tr!("Format"), [insert], cx)
}

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this tab has no note"))]
struct NoNote;

impl EventEmitter<ItemEvent> for DrawingBoard {}
impl EventEmitter<LinkFollowed> for DrawingBoard {}

impl Focusable for DrawingBoard {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for DrawingBoard {
    fn title(&self, _: &App) -> SharedString {
        match self.sheet.title() {
            "" => tr!("Drawing").into(),
            title => title.to_owned().into(),
        }
    }

    fn state(&self, _: &App) -> Value {
        json!({
            DRAWING: self.copy.as_ref().map(|copy| &copy.id),
            NTH: self.copy.as_ref().map(|copy| copy.nth),
            "corner": self.camera.map(|camera| camera.corner),
            "zoom": self.camera.map(|camera| camera.zoom),
        })
    }

    fn show_subpath(&mut self, subpath: &str, cx: &mut Context<Self>) {
        let copy = Copy::from_subpath(subpath);
        if let Some(copy) = copy.filter(|copy| self.copy.as_ref() != Some(copy)) {
            self.finish_writing(cx);
            self.finish_linking(cx);
            self.finish_naming(cx);
            self.finish_cropping(cx);
            self.copy = Some(copy);
            self.content.clear();
            self.camera = None;
            self.gesture = None;
            self.draft = None;
            self.undo.clear();
            self.redo.clear();
            self.selected.clear();
            self.follow(cx);
            cx.emit(ItemEvent::Changed);
            cx.emit(ItemEvent::Moved);
        }
    }

    fn has_problem(&self, cx: &App) -> bool {
        self.problem.is_some() || self.document.read(cx).problem().is_some()
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.document.read(cx).is_unsaved(cx)
    }

    fn source(&self, _: &App) -> Option<EntityId> {
        Some(self.document.entity_id())
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.finish_writing(cx);
        self.finish_linking(cx);
        self.finish_naming(cx);
        self.document.update(cx, |document, cx| document.flush(cx))
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.vault
            .update(cx, |vault, _| vault.leave_to_draft(&self.document))
            .ok();
    }
}

impl DrawingBoard {
    pub const KIND: &str = "drawing-board";

    fn new(
        document: Entity<Document>,
        vault: WeakEntity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        state: &Value,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = document.read(cx).buffer().clone();
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                this.follow_soon(cx);
            }),
            cx.observe(&document, |this, _, cx| {
                this.follow_permission(cx);
                cx.emit(ItemEvent::Changed);
            }),
            cx.on_release(|this, cx| {
                this.rest.clear(cx);
                this.active.clear(cx);
            }),
        ];
        let corner = serde_json::from_value(state["corner"].clone());
        let camera = corner.ok().zip(state["zoom"].as_f64());
        let mut this = Self {
            document,
            vault,
            workspace,
            copy: state[DRAWING].as_str().map(|id| Copy {
                id: id.to_owned(),
                nth: state[NTH].as_u64().unwrap_or(0) as usize,
            }),
            content: String::new(),
            sheet: Sheet::default(),
            sheet_version: 0,
            draft: None,
            draft_version: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            selected: HashSet::new(),
            settling: HashSet::new(),
            problem: None,
            tool: Tool::Select,
            style: Style::default(),
            camera: camera
                .filter(|(_, zoom)| *zoom > 0.)
                .map(|(corner, zoom)| Camera { corner, zoom }),
            view: Bounds::default(),
            pointer: (0., 0.),
            gesture: None,
            pressed_canvas: false,
            is_in_dialog: false,
            writing: None,
            linking: None,
            naming: None,
            cropping: None,
            measuring: None,
            locked: None,
            corner: None,
            told: None,
            rest: Layer::default(),
            active: Layer::default(),
            fonts: cx.text_system().all_font_names().into_iter().collect(),
            following: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    pub fn selected(&self) -> &HashSet<String> {
        &self.selected
    }

    /// Where a place of the canvas is in the window.
    pub fn position_of(&self, place: (f64, f64)) -> Option<Point<Pixels>> {
        Some(self.view.origin + self.camera?.shown(place))
    }

    /// Whether the picture has the last change.
    pub fn is_painted(&self) -> bool {
        self.rest.shot().map(|shot| shot.version) == Some(self.sheet_version)
    }

    fn is_read_only(&self, cx: &App) -> bool {
        self.document.read(cx).is_read_only()
    }

    /// Lets go of what cannot be written into the note any more.
    fn follow_permission(&mut self, cx: &mut Context<Self>) {
        if self.is_read_only(cx) {
            (self.writing, self.linking, self.naming) = (None, None, None);
            self.finish_cropping(cx);
            (self.gesture, self.draft) = (None, None);
            if !self.tool.only_looks() {
                self.tool = Tool::Select;
            }
        }
        cx.notify();
    }

    fn zoom(&self) -> f64 {
        self.camera.map_or(1., |camera| camera.zoom)
    }

    fn draft(&self) -> &Sheet {
        self.draft.as_ref().unwrap_or(&self.sheet)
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

    /// Shows what the note has now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let buffer = self.document.read(cx).buffer().read(cx);
        let found = note::find(buffer, self.copy.as_ref(), &self.content, &self.sheet);
        let is_known = |found: &note::Found| {
            self.copy.as_ref() == Some(&found.copy) && self.content == found.content
        };
        if self.problem.is_some() || !found.as_ref().is_some_and(is_known) {
            let was_written = self.keep_text_place();
            self.take(found, cx);
            if was_written {
                self.keep_text(cx);
            }
        }
    }

    fn take(&mut self, found: Option<note::Found>, cx: &mut Context<Self>) {
        let Some(found) = found else {
            self.gesture = None;
            self.draft = None;
            self.problem = Some(GONE.into());
            cx.emit(ItemEvent::Changed);
            cx.notify();
            return;
        };
        if self.problem.take().is_some() || self.sheet.title() != found.sheet.title() {
            cx.emit(ItemEvent::Changed);
        }
        self.copy = Some(found.copy);
        self.content = found.content;
        if !self.sheet.is_same(&found.sheet) {
            // Going back would undo what someone else did.
            self.undo.clear();
            self.redo.clear();
            if let Some(writing) = &mut self.writing {
                writing.before = found.sheet.clone();
            }
            if let Some(naming) = &mut self.naming {
                naming.before = found.sheet.clone();
            }
        }
        self.show(found.sheet);
        self.go_on(cx);
        cx.notify();
    }

    fn show(&mut self, sheet: Sheet) {
        self.sheet = sheet;
        self.sheet_version += 1;
        self.keep_selection();
    }

    /// Goes on with what the pointer does after the drawing changed elsewhere.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.gesture = self
            .gesture
            .take()
            .filter(|gesture| gesture.fits(&self.sheet, &self.selected));
        if self.gesture.is_some() {
            self.follow_pointer(self.pointer, Modifiers::default(), cx);
        } else {
            self.draft = None;
        }
    }

    fn report(&self, title: Text, error: &dyn std::fmt::Display, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.report(title, error, cx))
            .ok();
    }

    fn keep_selection(&mut self) {
        self.selected = self.sheet.unlocked(&self.selected);
        self.keep_cropping();
    }

    /// Elements with all that goes along with them, apart from what is locked.
    fn with_rest(&self, ids: &HashSet<String>) -> HashSet<String> {
        self.sheet.unlocked(&self.sheet.together(ids))
    }

    /// Makes a change that the user can undo.
    fn commit(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        if self.sheet.is_same(&sheet) || self.is_read_only(cx) {
            return;
        }
        let before = self.sheet.clone();
        self.remember(before.clone());
        self.write(&before, sheet, cx);
    }

    fn remember(&mut self, before: Sheet) {
        self.undo.push(before);
        if self.undo.len() > MOST_STEPS_BACK {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn write(&mut self, before: &Sheet, sheet: Sheet, cx: &mut Context<Self>) {
        if before.is_same(&sheet) || self.is_read_only(cx) {
            return;
        }
        if before.title() != sheet.title() {
            cx.emit(ItemEvent::Changed);
        }
        self.show(sheet.clone());
        let Some(copy) = self.copy.clone() else {
            return;
        };
        let buffer = self.document.read(cx).buffer().clone();
        let written = note::write(&buffer, &copy, &self.content, before, &sheet, cx);
        self.take(written, cx);
    }

    fn step(&mut self, is_back: bool, cx: &mut Context<Self>) {
        if self.is_read_only(cx) {
            return;
        }
        self.finish_writing(cx);
        let (from, to) = if is_back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(sheet) = from.pop() else {
            return;
        };
        let before = self.sheet.clone();
        to.push(before.clone());
        self.write(&before, sheet, cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.finish_cropping(cx);
        self.selected = self.sheet.ids().map(str::to_owned).collect();
        self.tool = Tool::Select;
        cx.notify();
    }

    fn choose(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if !tool.only_looks() && self.is_read_only(cx) {
            return;
        }
        self.finish_writing(cx);
        self.finish_cropping(cx);
        self.tool = tool;
        if tool != Tool::Select {
            self.selected.clear();
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let is_shortcut = modifiers.platform || modifiers.control || modifiers.alt;
        if self.writing.is_some()
            || self.linking.is_some()
            || self.naming.is_some()
            || self.gesture.is_some() && event.keystroke.key != "escape"
            || is_shortcut
            || self.problem.is_some()
        {
            return;
        }
        let far = if modifiers.shift { 10. } else { 1. };
        let nudge = match event.keystroke.key.as_str() {
            "left" => Some((-far, 0.)),
            "right" => Some((far, 0.)),
            "up" => Some((0., -far)),
            "down" => Some((0., far)),
            _ => None,
        };
        if let Some(by) = nudge {
            let ids = self.sheet.with_framed(&self.selected);
            self.change(|sheet| sheet.moved(&ids, by).framed(&ids), cx);
        } else {
            match event.keystroke.key.as_str() {
                "backspace" | "delete" => self.delete_selected(cx),
                "escape" => {
                    if !self.step_out(cx) {
                        return;
                    }
                }
                "enter" => {
                    if self.finish_cropping(cx) {
                        return cx.stop_propagation();
                    }
                    if let Some(picture) = self.croppable().map(str::to_owned) {
                        cx.stop_propagation();
                        return self.start_cropping(&picture, cx);
                    }
                    if let Some(frame) = self.nameable().map(str::to_owned) {
                        cx.stop_propagation();
                        return self.edit_name(frame, window, cx);
                    }
                    let only = self.sheet.only(&self.selected);
                    let Some(shape) = only.filter(|id| self.sheet.holds_text(id)) else {
                        return;
                    };
                    let shape = shape.to_owned();
                    self.write_in(&shape, window, cx);
                }
                key => match bar::tool_for_key(key) {
                    Some(tool) => self.choose(tool, cx),
                    None => return,
                },
            }
        }
        cx.stop_propagation();
    }

    fn zoom_by(&mut self, factor: f64, fixed: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let fixed = fixed.unwrap_or_else(|| self.view.center());
        if let Some(camera) = self.camera {
            self.camera = Some(camera.zoomed(camera.zoom * factor, fixed, self.view));
            cx.emit(ItemEvent::Moved);
            cx.notify();
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(LINE_HEIGHT);
        if event.modifiers.platform || event.modifiers.control {
            let factor = (f64::from(delta.y) / 200.).exp();
            return self.zoom_by(factor, Some(event.position), cx);
        }
        if let Some(camera) = self.camera {
            self.camera = Some(camera.moved(delta));
            cx.emit(ItemEvent::Moved);
            cx.notify();
        }
    }

    fn set_view(&mut self, view: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.view == view && self.camera.is_some() {
            return;
        }
        self.view = view;
        if self.camera.is_none() {
            let bounds = self.sheet.bounds(None);
            self.camera = Some(bounds.map_or_else(
                || Camera::centered(view),
                |area| Camera::around(area, view, 1.),
            ));
        }
        // The size is known while the window draws, when a change does not make it draw again.
        let board = cx.weak_entity();
        cx.defer(move |cx| {
            board.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    /// Asks for the pictures that show now.
    fn paint(&mut self, scale_factor: f64, cx: &mut Context<Self>) {
        let Some(camera) = self.camera else {
            return;
        };
        let scale = camera.zoom * scale_factor;
        let shown = camera.area(self.view);
        let area = camera.painted(self.view);
        let gesture = self.gesture.as_ref().filter(|_| self.draft.is_some());
        let changes = gesture.map(|_| self.draft().changed_from(&self.sheet));
        let is_erasing = matches!(gesture, Some(Gesture::Erase(_)));
        let is_settling = changes.is_none() && !self.settling.is_empty();
        let active = changes.clone().unwrap_or_else(|| self.settling.clone());

        // Until the changing elements show on their own, they stay in the picture of the others.
        let has_active = self
            .active
            .shot()
            .is_some_and(|shot| shot.of == Of::Only(active.clone()));
        let mut hidden = match changes {
            Some(changes) if is_erasing || has_active => changes,
            _ => HashSet::new(),
        };
        // New elements are not in it anyway, and it need not be painted again for them.
        hidden.retain(|id| self.sheet.contains(id));
        hidden.extend(self.writing.as_ref().map(|writing| writing.id.clone()));
        let mut rest = Shot {
            version: self.sheet_version,
            area,
            scale,
            of: Of::AllBut(hidden),
        };
        self.rest.keep_area(&mut rest, shown);
        let is_there = self.rest.shot() == Some(&rest);
        if is_settling && is_there {
            self.settling.clear();
        }
        let sheet = match &self.cropping {
            Some(cropping) => self.sheet.with_whole_behind(&cropping.id),
            None => self.sheet.clone(),
        };
        self.rest
            .want(rest, picture(sheet), |this: &mut Self| &mut this.rest, cx);

        if active.is_empty() || is_erasing || (is_settling && is_there) {
            self.active.clear(cx);
            return;
        }
        let bounds = self.draft().bounds(Some(&active));
        let Some([left, top, right, bottom]) = bounds else {
            return;
        };
        let around = [
            (left - AROUND_CHANGES).max(area[0]),
            (top - AROUND_CHANGES).max(area[1]),
            (right + AROUND_CHANGES).min(area[2]),
            (bottom + AROUND_CHANGES).min(area[3]),
        ];
        if around[0] < around[2] && around[1] < around[3] {
            let shot = Shot {
                version: self.draft_version,
                area: around,
                scale,
                of: Of::Only(active),
            };
            let sheet = self.draft().clone();
            self.active
                .want(shot, picture(sheet), |this: &mut Self| &mut this.active, cx);
        }
    }

    /// The lines around what is selected.
    fn marks(&self, cx: &App) -> Vec<gpui::AnyElement> {
        let Some(camera) = self.camera else {
            return Vec::new();
        };
        let accent = cx.theme().colors.accent;
        let frame = |[left, top, right, bottom]: [f64; 4], room: Pixels| {
            let from = camera.shown((left, top)) - gpui::point(room, room);
            let to = camera.shown((right, bottom)) + gpui::point(room, room);
            div()
                .absolute()
                .left(from.x)
                .top(from.y)
                .w(to.x - from.x)
                .h(to.y - from.y)
                .border_1()
                .border_color(accent)
        };
        let handle = |place: (f64, f64)| {
            let at = camera.shown(place) - gpui::point(HANDLE / 2., HANDLE / 2.);
            div()
                .absolute()
                .left(at.x)
                .top(at.y)
                .size(HANDLE)
                .rounded(px(2.))
                .border_1()
                .border_color(accent)
                .bg(gpui::white())
                .into_any_element()
        };
        let is_read_only = self.is_read_only(cx);
        let mut marks = Vec::new();
        if let Some(area) = self.marquee() {
            let area = frame(area, Pixels::ZERO).bg(accent.opacity(0.1));
            marks.push(area.into_any_element());
        }
        for id in self.targets() {
            if let Some(area) = self.draft().bounds(Some(&HashSet::from([id.to_owned()]))) {
                marks.push(
                    frame(area, px(4.))
                        .rounded(px(4.))
                        .border_2()
                        .into_any_element(),
                );
            }
        }
        if let Some(corners) = self.whole_corners() {
            let whole = corners.map(|corner| camera.shown(corner));
            marks.push(outline(whole, accent.opacity(0.4)).into_any_element());
            let handles = self.cropping_handles();
            let part = [0, 2, 4, 6].map(|corner| camera.shown(handles[corner].1));
            marks.push(outline(part, accent).into_any_element());
            marks.extend(handles.into_iter().map(|(_, place)| handle(place)));
        } else if let Some(selection) = self.selection().filter(|_| self.has_box()) {
            let corners = selection.corners();
            let shown = corners.map(|corner| camera.shown(corner));
            marks.push(outline(shown, accent).into_any_element());
            if self.marquee().is_none() && !is_read_only {
                marks.extend(corners.map(handle));
                if self.can_turn() {
                    let turner = handle(selection.turner(camera.zoom));
                    marks.push(turner);
                }
            }
        }
        if let Some((_, points)) = self.selected_line().filter(|_| !is_read_only) {
            let middles = self.new_corners().into_iter();
            marks.extend(middles.map(|(_, middle, is_fixed)| {
                let at = camera.shown(middle) - gpui::point(HANDLE / 2., HANDLE / 2.);
                div()
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .size(HANDLE)
                    .rounded_full()
                    .bg(accent.opacity(if is_fixed { 1. } else { 0.5 }))
                    .into_any_element()
            }));
            marks.extend(points.into_iter().map(handle));
        }
        marks
    }

    fn canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scale_factor = f64::from(window.scale_factor());
        self.paint(scale_factor, cx);
        let view = cx.entity();
        let listeners = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, cx| {
                view.update(cx, |this, cx| this.set_view(bounds, cx));
                let dragged = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        dragged.update(cx, |this, cx| this.on_drag(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        view.update(cx, |this, cx| this.on_release(cx));
                    }
                });
            },
        );
        let layers = self.camera.map(|camera| {
            let rest = self.rest.element(&camera, scale_factor);
            let active = self.active.element(&camera, scale_factor);
            (rest, active)
        });
        let (rest, active) = layers.unwrap_or_default();
        let background = Rgba::try_from(self.sheet.background());
        div()
            .id("drawing-canvas")
            .debug_selector(|| "drawing-canvas".into())
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(background.map_or(gpui::white(), Into::into))
            .when(self.is_in_dialog, |canvas| {
                canvas.rounded_b(dialog_radius(cx.theme()))
            })
            .cursor(match self.tool {
                Tool::Select => CursorStyle::Arrow,
                Tool::Hand if self.gesture.is_some() => CursorStyle::ClosedHand,
                Tool::Hand => CursorStyle::OpenHand,
                Tool::Text => CursorStyle::IBeam,
                Tool::Figure(_) | Tool::Freehand | Tool::Frame | Tool::Eraser => {
                    CursorStyle::Crosshair
                }
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_menu))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_drop(cx.listener(Self::drop_files))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom_by(1. + f64::from(event.delta), Some(event.position), cx);
            }))
            .child(listeners.absolute().size_full())
            .children(rest)
            .children(active)
            .children(self.marks(cx))
            .children(self.told(window, cx))
            .children(self.link_marks(cx))
            .children(self.writing_field(cx))
            .children(self.naming_field(cx))
    }
}

fn picture(sheet: Sheet) -> impl FnOnce(&Shot) -> Option<String> + Send + 'static {
    move |shot| {
        let svg = match &shot.of {
            Of::Only(ids) => sheet.picture(shot.area, false, |id| ids.contains(id)),
            Of::AllBut(ids) => {
                // The canvas has the color of the drawing when it can read it.
                let is_unread = Rgba::try_from(sheet.background()).is_err();
                sheet.picture(shot.area, is_unread, |id| !ids.contains(id))
            }
        };
        Some(svg.markup)
    }
}

/// The line around what is selected, which can be turned.
fn outline(corners: [Point<Pixels>; 4], color: gpui::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let mut path = PathBuilder::stroke(px(1.));
            let corners = corners.map(|corner| bounds.origin + corner);
            path.move_to(corners[3]);
            for corner in corners {
                path.line_to(corner);
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

impl Render for DrawingBoard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let canvas = self
            .problem
            .is_none()
            .then(|| self.canvas(window, cx).into_any_element());
        let mut context = BOARD.to_owned();
        if self.writing.is_some() || self.linking.is_some() || self.naming.is_some() {
            context.extend([" ", edits::WRITES]);
        }
        let board = div()
            .id("drawing-board")
            .role(Role::Group)
            .aria_label(self.spoken_name())
            .key_context(context.as_str())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(
                cx.listener(|this, _: &IncreaseFontSize, _, cx| this.zoom_by(ZOOM_STEP, None, cx)),
            )
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.zoom_by(1. / ZOOM_STEP, None, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| {
                this.zoom_by(1. / this.zoom(), None, cx);
            }));
        let Some(canvas) = canvas else {
            let problem = self.problem.clone().unwrap_or_default();
            let problem = Label::new(problem).tone(Tone::Muted);
            return board.items_center().justify_center().child(problem);
        };
        self.with_edits(board, cx).child(self.bar(cx)).child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.with_menu(canvas, cx))
                .child(self.bars_over_canvas(cx)),
        )
    }
}
