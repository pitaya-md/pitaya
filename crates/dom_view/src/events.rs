//! What the user does in a view, told to the plugin as DOM events.

use std::time::Duration;

use editor::actions::{Copy, SelectAll};
use gpui::{
    App, ClipboardItem, Context, DispatchPhase, Entity, Focusable, Hitbox, KeyUpEvent, Keystroke,
    KeystrokeEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, ScrollEvent, SharedString, Subscription, Window, WindowTextSystem, px,
};
use plugin_host::{DomEvent, dom::NodeId};
use rustc_hash::FxHashSet;
use serde_json::{Map, Value};
use taffy::Point;
use ui::ThemeContext;

use crate::{
    boxes::{BoxId, Content},
    inline::FragmentKind,
    selection::TextPlace,
    style::Interaction,
    text::run,
    thumb::{Axis, Thumb},
    view::{DomView, ShownTooltip, word_at},
};

const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
/// How far the pointer moves before a press on text selects instead of clicking.
const DRAG_DISTANCE: f32 = 3.0;
const LINE_HEIGHT: Pixels = px(20.0);

#[derive(Debug, Default)]
pub(crate) struct Pointer {
    /// The element under the pointer.
    over: Option<NodeId>,
    press: Option<Press>,
    thumb: Option<HeldThumb>,
    pub(crate) drag: Option<Drag>,
}

/// An element that the user drags to another one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    node: NodeId,
    /// Where the user holds the element, from its corner.
    pub(crate) grab: Point<f32>,
}

#[derive(Clone, Copy, Debug)]
enum DragEnd {
    /// The user let go, over the view or elsewhere.
    Released {
        is_over: bool,
    },
    Cancelled,
}

/// A thumb that the user drags.
#[derive(Clone, Copy, Debug)]
struct HeldThumb {
    id: BoxId,
    axis: Axis,
    grab: f32,
}

#[derive(Clone, Copy, Debug)]
struct Press {
    node: NodeId,
    button: MouseButton,
    position: gpui::Point<Pixels>,
}

fn modifiers(details: &mut Map<String, Value>, modifiers: Modifiers) {
    details.insert("ctrlKey".into(), modifiers.control.into());
    details.insert("shiftKey".into(), modifiers.shift.into());
    details.insert("altKey".into(), modifiers.alt.into());
    details.insert("metaKey".into(), modifiers.platform.into());
}

fn button_index(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Navigate(gpui::NavigationDirection::Back) => 3,
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => 4,
    }
}

fn button_mask(button: MouseButton) -> u8 {
    [1, 4, 2, 8, 16][usize::from(button_index(button))]
}

/// The name that the DOM gives to a key.
fn key_name(key: &Keystroke) -> String {
    let name = match key.key.as_str() {
        "enter" => "Enter",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "tab" => "Tab",
        "space" => " ",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "insert" => "Insert",
        name => {
            let is_function_key = name.len() > 1
                && name.starts_with('f')
                && name[1..].chars().all(|digit| digit.is_ascii_digit());
            if is_function_key {
                return name.to_uppercase();
            }
            if let Some(text) = &key.key_char {
                return text.clone();
            }
            return if key.modifiers.shift {
                name.to_uppercase()
            } else {
                name.to_owned()
            };
        }
    };
    name.to_owned()
}

/// The physical key, as well as the name of the key tells it.
fn key_code(key: &Keystroke) -> String {
    let mut characters = key.key.chars();
    match (characters.next(), characters.next()) {
        (Some(letter), None) if letter.is_ascii_alphabetic() => {
            format!("Key{}", letter.to_ascii_uppercase())
        }
        (Some(digit), None) if digit.is_ascii_digit() => format!("Digit{digit}"),
        (Some(sign), None) => match sign {
            '-' => "Minus",
            '=' => "Equal",
            '[' => "BracketLeft",
            ']' => "BracketRight",
            '\\' => "Backslash",
            ';' => "Semicolon",
            '\'' => "Quote",
            '`' => "Backquote",
            ',' => "Comma",
            '.' => "Period",
            '/' => "Slash",
            _ => "",
        }
        .to_owned(),
        _ if key.key == "space" => "Space".to_owned(),
        _ => key_name(key),
    }
}

impl DomView {
    fn send(&self, event: DomEvent, cx: &mut Context<Self>) {
        self.document
            .update(cx, |document, cx| document.send(event, cx));
    }

    fn send_if_heard(
        &self,
        kind: &str,
        node: NodeId,
        details: &Map<String, Value>,
        cx: &mut Context<Self>,
    ) {
        if self.document.read(cx).hears(node, kind) {
            let mut event = DomEvent::new(kind, node);
            event.details.clone_from(details);
            self.send(event, cx);
        }
    }

    /// Sends an event that does not bubble.
    fn send_to(
        &self,
        kind: &str,
        node: NodeId,
        details: &Map<String, Value>,
        cx: &mut Context<Self>,
    ) {
        let document = self.document.read(cx).document();
        let is_heard = document
            .element(node)
            .is_some_and(|element| element.listeners.contains(kind));
        if is_heard {
            let mut event = DomEvent::new(kind, node);
            event.details.clone_from(details);
            self.send(event, cx);
        }
    }

    /// The members that all mouse events have. Places are those of the window, which are also
    /// what `getBoundingClientRect` answers with.
    fn mouse_details(
        &self,
        node: NodeId,
        position: gpui::Point<Pixels>,
        held: Modifiers,
        button: Option<MouseButton>,
        pressed: Option<MouseButton>,
    ) -> Map<String, Value> {
        let mut details = Map::new();
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        for name in ["clientX", "pageX", "screenX", "x"] {
            details.insert(name.into(), x.into());
        }
        for name in ["clientY", "pageY", "screenY", "y"] {
            details.insert(name.into(), y.into());
        }
        if let Some(area) = self.area_of(node) {
            details.insert("offsetX".into(), (x - area.left).into());
            details.insert("offsetY".into(), (y - area.top).into());
        }
        details.insert("button".into(), button.map_or(0, button_index).into());
        details.insert("buttons".into(), pressed.map_or(0, button_mask).into());
        modifiers(&mut details, held);
        details
    }

    /// Tells the plugin that the user clicked on something that is none of its own, which closes
    /// what it has open.
    pub fn clicked_elsewhere(&self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (button, held) = (Some(event.button), event.modifiers);
        let details = self.mouse_details(self.root, event.position, held, button, None);
        for name in ["pointerdown", "mousedown", "pointerup", "mouseup", "click"] {
            self.send_if_heard(name, self.root, &details, cx);
        }
    }

    /// Whether a mouse button went down on something of the view and is still down.
    pub fn is_pressed(&self) -> bool {
        self.pointer.press.is_some()
    }

    fn node_at(&self, position: gpui::Point<Pixels>) -> Option<NodeId> {
        let (x, y) = (position.x.into(), position.y.into());
        let mut targets = self.list.targets.iter().rev();
        targets
            .find(|target| target.area.contains(x, y))
            .map(|target| target.node)
    }

    fn path(&self, node: NodeId, cx: &App) -> Vec<NodeId> {
        let document = self.document.read(cx).document();
        std::iter::successors(Some(node), |node| {
            document
                .get(*node)
                .map(|node| node.parent)
                .filter(|parent| *parent != NodeId::DOCUMENT)
        })
        .collect()
    }

    fn update_interaction(
        &mut self,
        update: impl FnOnce(&mut Interaction),
        cx: &mut Context<Self>,
    ) {
        let mut interaction = self.document.read(cx).interaction().clone();
        update(&mut interaction);
        self.document
            .update(cx, |document, cx| document.set_interaction(interaction, cx));
    }

    fn point_at(
        &mut self,
        over: Option<NodeId>,
        details: &Map<String, Value>,
        cx: &mut Context<Self>,
    ) {
        if self.pointer.over == over {
            return;
        }
        let left = std::mem::replace(&mut self.pointer.over, over);
        let is_there = |node: &NodeId| self.document.read(cx).document().get(*node).is_some();
        let left = left.filter(is_there);
        let old = left.map(|node| self.path(node, cx)).unwrap_or_default();
        let new = over.map(|node| self.path(node, cx)).unwrap_or_default();
        for prefix in ["pointer", "mouse"] {
            if let Some(node) = left {
                self.send_if_heard(&format!("{prefix}out"), node, details, cx);
            }
            for node in old.iter().filter(|node| !new.contains(node)) {
                self.send_to(&format!("{prefix}leave"), *node, details, cx);
            }
            if let Some(node) = over {
                self.send_if_heard(&format!("{prefix}over"), node, details, cx);
            }
            for node in new.iter().rev().filter(|node| !old.contains(node)) {
                self.send_to(&format!("{prefix}enter"), *node, details, cx);
            }
        }
        self.show_tooltip_for(&new, cx);
        let hovered: FxHashSet<NodeId> = new.into_iter().collect();
        self.update_interaction(|interaction| interaction.hovered = hovered, cx);
    }

    fn show_tooltip_for(&mut self, path: &[NodeId], cx: &mut Context<Self>) {
        let document = self.document.read(cx).document();
        let label = path.iter().find_map(|node| {
            let element = document.element(*node)?;
            let text = element
                .attribute("aria-label")
                .or_else(|| element.attribute("title"))?;
            (!text.trim().is_empty()).then(|| (*node, SharedString::from(text.to_owned())))
        });
        if self.tooltip.as_ref().map(|tooltip| tooltip.node)
            == label.as_ref().map(|(node, _)| *node)
        {
            return;
        }
        if self.tooltip.take().is_some() {
            cx.notify();
        }
        self.tooltip_task = label.map(|(node, text)| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(TOOLTIP_DELAY).await;
                let shown = view.update(cx, |view, cx| {
                    view.tooltip = Some(ShownTooltip { node, text });
                    cx.notify();
                });
                if shown.is_err() {
                    log::debug!("the view closed before its tooltip came");
                }
            })
        });
    }

    fn mouse_moved(
        &mut self,
        event: &MouseMoveEvent,
        is_over: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let position = event.position;
        if self.pointer.thumb.is_some() {
            self.drag_thumb(position, cx);
            return;
        }
        let over = is_over.then(|| self.node_at(position)).flatten();
        let details = |view: &Self, node| {
            view.mouse_details(node, position, event.modifiers, None, event.pressed_button)
        };
        if self.pointer.over != over {
            let node = over.or(self.pointer.over).unwrap_or(self.root);
            let details = details(self, node);
            self.point_at(over, &details, cx);
        }
        // While a button is down, the element that it was pressed on hears of all movement.
        let pressed = self.pointer.press.map(|press| press.node);
        if let Some(node) = over.or(pressed) {
            let details = details(self, node);
            self.send_if_heard("pointermove", node, &details, cx);
            self.send_if_heard("mousemove", node, &details, cx);
        }
        self.start_drag(event, cx);
        if let Some(drag) = self.pointer.drag {
            let event = self
                .event_under("dragover", position, over, details, window, cx)
                .unwrap_or_else(|| DomEvent {
                    details: details(self, drag.node),
                    ..DomEvent::new("drag", drag.node)
                });
            self.send(event, cx);
            cx.notify();
            return;
        }
        self.drag_selection(position, window.text_system(), cx);
    }

    /// An event of a drag for the element under the pointer. That is `over`, or something in
    /// another view of the plugin. Nothing goes from one plugin to another, because each has a
    /// document of its own.
    fn event_under(
        &self,
        kind: &str,
        position: gpui::Point<Pixels>,
        over: Option<NodeId>,
        details: impl Fn(&Self, NodeId) -> Map<String, Value>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<DomEvent> {
        let event = |view: &Self, node| DomEvent {
            details: details(view, node),
            ..DomEvent::new(kind, node)
        };
        if let Some(node) = over {
            return Some(event(self, node));
        }
        let this = cx.entity_id();
        let mut views = self.document.read(cx).views();
        views.find_map(|view| {
            if view.entity_id() == this {
                return None;
            }
            let view = view.read(cx);
            let node = view.is_hovered(window).then(|| view.node_at(position))??;
            Some(event(view, node))
        })
    }

    /// The element that moves along when the user drags from a node.
    fn draggable(&self, node: NodeId, cx: &App) -> Option<NodeId> {
        let document = self.document.read(cx).document();
        self.path(node, cx).into_iter().find(|node| {
            let element = document.element(*node);
            element.is_some_and(|element| element.attribute("draggable") == Some("true"))
        })
    }

    fn start_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(press) = self.pointer.press else {
            return;
        };
        if self.pointer.drag.is_some()
            || press.button != MouseButton::Left
            || event.pressed_button != Some(MouseButton::Left)
            || (event.position - press.position).magnitude() < f64::from(DRAG_DISTANCE)
        {
            return;
        }
        let Some(node) = self.draggable(press.node, cx) else {
            return;
        };
        let Some(area) = self.area_of(node) else {
            return;
        };
        let grab = Point {
            x: f32::from(press.position.x) - area.left,
            y: f32::from(press.position.y) - area.top,
        };
        self.pointer.drag = Some(Drag { node, grab });
        let mut start = DomEvent::new("dragstart", node);
        start.details = self.mouse_details(
            node,
            press.position,
            event.modifiers,
            None,
            Some(press.button),
        );
        self.send(start, cx);
    }

    /// Ends a drag after everything else that the end of the press means. The guest leaves out
    /// what a drag silences.
    fn end_drag(
        &mut self,
        position: gpui::Point<Pixels>,
        held: Modifiers,
        end: DragEnd,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.pointer.drag.take().is_none() {
            return;
        }
        let details = |view: &Self, node| view.mouse_details(node, position, held, None, None);
        let dropped = match end {
            DragEnd::Released { is_over } => {
                let over = is_over.then(|| self.node_at(position)).flatten();
                self.event_under("drop", position, over, details, window, cx)
            }
            DragEnd::Cancelled => None,
        };
        // The plugin may have removed what the user dragged.
        let event = dropped.unwrap_or_else(|| DomEvent {
            details: details(self, self.root),
            ..DomEvent::new("dragend", self.root)
        });
        self.send(event, cx);
        cx.notify();
    }

    fn drag_selection(
        &mut self,
        position: gpui::Point<Pixels>,
        system: &WindowTextSystem,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.pointer.press else {
            return;
        };
        if !self.selection.is_dragging || press.button != MouseButton::Left {
            return;
        }
        let distance = (position - press.position).magnitude();
        if self.selection.is_empty() && distance < f64::from(DRAG_DISTANCE) {
            return;
        }
        if let Some(place) = self.text_place(position, system) {
            self.selection.extend(&self.tree, place);
            cx.notify();
        }
    }

    /// The place in the text that is nearest to a point in the window.
    fn text_place(
        &self,
        position: gpui::Point<Pixels>,
        system: &WindowTextSystem,
    ) -> Option<TextPlace> {
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        let mut targets = self.list.targets.iter().rev();
        let id = targets
            .clone()
            .find(|target| target.area.contains(x, y) && target.text.is_some())
            .or_else(|| {
                targets
                    .by_ref()
                    .filter(|target| target.text.is_some())
                    .min_by(|one, other| {
                        let distance =
                            |area: &crate::area::Area| (area.top - y).max(y - area.bottom).max(0.0);
                        distance(&one.area).total_cmp(&distance(&other.area))
                    })
            })?
            .text?;
        self.place_in(id, x, y, system)
    }

    fn place_in(&self, id: BoxId, x: f32, y: f32, system: &WindowTextSystem) -> Option<TextPlace> {
        let content = self.tree[id].inline()?;
        let (left, top) = self.text_origin(id)?;
        let (x, y) = (x - left, y - top);
        let index = content
            .lines
            .partition_point(|line| line.top + line.height <= y)
            .min(content.lines.len().checked_sub(1)?);
        let line = &content.lines[index];
        let texts = line
            .fragments
            .iter()
            .filter_map(|fragment| match &fragment.kind {
                FragmentKind::Text(range) => Some((fragment, range)),
                FragmentKind::Atom(_) | FragmentKind::Ellipsis => None,
            });
        let mut offset = line.range.start;
        for (fragment, range) in texts {
            if x < fragment.x {
                break;
            }
            offset = range.end;
            if x < fragment.x + fragment.width {
                let text = &content.text[range.clone()];
                let style = &content.pieces[fragment.piece].style.text;
                let shaped =
                    system.layout_line(text, px(style.font_size), &[run(style, text.len())], None);
                offset = range.start + shaped.closest_index_for_x(px(x - fragment.x));
                break;
            }
        }
        Some(TextPlace { id, offset })
    }

    fn focusable(&self, node: NodeId, cx: &App) -> Option<NodeId> {
        let document = self.document.read(cx).document();
        self.path(node, cx).into_iter().find(|node| {
            document.element(*node).is_some_and(|element| {
                let is_control = matches!(
                    &*element.tag,
                    "button" | "input" | "select" | "textarea" | "summary"
                );
                let is_link = &*element.tag == "a" && element.attribute("href").is_some();
                !element.control_state().disabled
                    && (is_control || is_link || element.attribute("tabindex").is_some())
            })
        })
    }

    /// Moves the focus within the document. The guest tells the plugin of it.
    pub(crate) fn focus_node(&mut self, node: Option<NodeId>, shows: bool, cx: &mut Context<Self>) {
        let old = self.document.read(cx).interaction().focused;
        if old != node {
            if let Some(old) = old {
                self.send(DomEvent::new("blur", old), cx);
            }
            if let Some(node) = node {
                self.send(DomEvent::new("focus", node), cx);
            }
        }
        let around = node.map(|node| self.path(node, cx)).unwrap_or_default();
        self.update_interaction(
            |interaction| {
                interaction.focused = node;
                interaction.shows_focus = shows;
                interaction.around_focus = around.into_iter().collect();
            },
            cx,
        );
    }

    pub(crate) fn focus_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn mouse_pressed(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tooltip = None;
        self.tooltip_task = None;
        if event.button == MouseButton::Left && self.take_thumb(event.position) {
            self.drag_thumb(event.position, cx);
            return;
        }
        let Some(node) = self.node_at(event.position) else {
            return;
        };
        self.pointer.press = Some(Press {
            node,
            button: event.button,
            position: event.position,
        });
        let mut details = self.mouse_details(
            node,
            event.position,
            event.modifiers,
            Some(event.button),
            Some(event.button),
        );
        details.insert("detail".into(), event.click_count.into());
        self.send_if_heard("pointerdown", node, &details, cx);
        self.send_if_heard("mousedown", node, &details, cx);
        let pressed: FxHashSet<NodeId> = self.path(node, cx).into_iter().collect();
        self.update_interaction(|interaction| interaction.pressed = pressed, cx);

        let focusable = self.focusable(node, cx);
        let is_field = focusable.is_some_and(|node| self.fields.editor(node).is_some());
        if !is_field {
            window.focus(&self.focus, cx);
            self.focus_node(focusable, false, cx);
        }
        let is_draggable = self.draggable(node, cx).is_some();
        if event.button == MouseButton::Left && !is_field && !is_draggable {
            self.press_text(event, focusable.is_some(), window, cx);
        }
    }

    fn press_text(
        &mut self,
        event: &MouseDownEvent,
        is_control: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = (event.position.x.into(), event.position.y.into());
        let mut targets = self.list.targets.iter().rev();
        let text = targets
            .find(|target| target.area.contains(x, y))
            .and_then(|target| target.text)
            .filter(|_| !is_control);
        let had_selection = !self.selection.is_empty();
        let place = text.and_then(|id| self.place_in(id, x, y, window.text_system()));
        match (place, event.click_count) {
            (Some(place), 2) => {
                let text = self.tree[place.id].inline().map(|content| &content.text);
                let word = text.map(|text| word_at(text, place.offset));
                if let Some(word) = word {
                    self.selection.select(&self.tree, place.id, word);
                }
            }
            (Some(place), count) if count > 2 => {
                let length = self.tree[place.id]
                    .inline()
                    .map_or(0, |content| content.text.len());
                self.selection.select(&self.tree, place.id, 0..length);
            }
            (Some(place), _) => self.selection.start(&self.tree, place),
            (None, _) => self.selection.clear(),
        }
        if had_selection || !self.selection.is_empty() {
            cx.notify();
        }
    }

    fn mouse_released(&mut self, event: &MouseUpEvent, is_over: bool, cx: &mut Context<Self>) {
        if self.pointer.thumb.take().is_some() {
            cx.notify();
            return;
        }
        let Some(press) = self.pointer.press.take() else {
            return;
        };
        self.selection.is_dragging = false;
        let over = is_over.then(|| self.node_at(event.position)).flatten();
        let node = over.unwrap_or(press.node);
        if self.document.read(cx).document().get(node).is_none() {
            return;
        }
        let mut details = self.mouse_details(
            node,
            event.position,
            event.modifiers,
            Some(event.button),
            None,
        );
        details.insert("detail".into(), event.click_count.into());
        self.send_if_heard("pointerup", node, &details, cx);
        self.send_if_heard("mouseup", node, &details, cx);
        self.update_interaction(|interaction| interaction.pressed.clear(), cx);
        if over.is_none() || !self.selection.is_empty() && event.click_count == 1 {
            return;
        }
        // A click belongs to the innermost element that has both ends of it.
        let pressed = self.path(press.node, cx);
        let common = self
            .path(node, cx)
            .into_iter()
            .find(|node| pressed.contains(node));
        let Some(node) = common else {
            return;
        };
        match press.button {
            MouseButton::Left => {
                if !self.is_own_control(node) {
                    self.click(node, details, event.click_count, cx);
                }
            }
            MouseButton::Right => self.send_if_heard("contextmenu", node, &details, cx),
            MouseButton::Middle | MouseButton::Navigate(_) => {
                self.send_if_heard("auxclick", node, &details, cx);
            }
        }
    }

    /// Whether the element is a control of ours, which tells the plugin itself.
    fn is_own_control(&self, node: NodeId) -> bool {
        self.tree.of_node(node).is_some_and(
            |id| matches!(self.tree[id].content, Content::Control(kind) if kind.is_ours()),
        )
    }

    pub(crate) fn click(
        &self,
        node: NodeId,
        details: Map<String, Value>,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        let document = self.document.read(cx);
        // The guest follows links, submits forms and checks the box of a label.
        let has_default = self.path(node, cx).into_iter().any(|node| {
            document.document().element(node).is_some_and(|element| {
                matches!(
                    &*element.tag,
                    "a" | "button" | "input" | "label" | "summary"
                )
            })
        });
        let is_heard = document.hears(node, "click");
        let is_double = count == 2 && document.hears(node, "dblclick");
        if has_default || is_heard {
            let mut event = DomEvent::new("click", node);
            event.details.clone_from(&details);
            self.send(event, cx);
        }
        if is_double {
            let mut event = DomEvent::new("dblclick", node);
            event.details = details;
            self.send(event, cx);
        }
    }

    fn wheel_turned(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(LINE_HEIGHT);
        if let Some(node) = self.node_at(event.position)
            && self.document.read(cx).hears(node, "wheel")
        {
            let mut details = self.mouse_details(node, event.position, event.modifiers, None, None);
            details.insert("deltaX".into(), f32::from(-delta.x).into());
            details.insert("deltaY".into(), f32::from(-delta.y).into());
            details.insert("deltaMode".into(), 0.into());
            let mut wheel = DomEvent::new("wheel", node);
            wheel.details = details;
            self.send(wheel, cx);
        }
        let (mut across, mut down) = (-f32::from(delta.x), -f32::from(delta.y));
        if event.modifiers.shift && across == 0.0 {
            std::mem::swap(&mut across, &mut down);
        }
        if across.abs() > down.abs() {
            down = 0.0;
        } else {
            across = 0.0;
        }
        let (x, y) = (event.position.x.into(), event.position.y.into());
        let list = self.list.clone();
        // Boxes come before those inside of them.
        for scroller in list.scrollers.iter().rev() {
            if !scroller.area.contains(x, y) || self.tree.get(scroller.id).is_none() {
                continue;
            }
            let at = self.scroll_of(scroller.node);
            let to = Point {
                x: if scroller.scrolls.x {
                    at.x + across
                } else {
                    at.x
                },
                y: if scroller.scrolls.y {
                    at.y + down
                } else {
                    at.y
                },
            };
            if self.scroll_to(scroller.id, to) {
                self.tell_scroll(scroller.node, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
    }

    fn scroll_of(&self, node: NodeId) -> Point<f32> {
        self.scrolls.get(&node).copied().unwrap_or(Point::ZERO)
    }

    /// The thumbs of the boxes that the pointer is over, and the one that the user drags.
    pub(crate) fn thumbs(&self, is_over: bool, window: &Window, cx: &App) -> Vec<PaintQuad> {
        let position = window.mouse_position();
        let (x, y) = (position.x.into(), position.y.into());
        let colors = &cx.theme().colors;
        let held = self.pointer.thumb;
        let mut quads = Vec::new();
        for scroller in &self.list.scrollers {
            for axis in Axis::BOTH {
                let is_held = held.is_some_and(|held| held.id == scroller.id && held.axis == axis);
                if !is_held && (!is_over || !scroller.area.contains(x, y)) {
                    continue;
                }
                let offset = self.scroll_of(scroller.node);
                if let Some(thumb) = Thumb::new(scroller, axis, offset) {
                    let is_strong = is_held || held.is_none() && thumb.contains(position);
                    quads.push(thumb.quad(if is_strong {
                        colors.scrollbar_hover
                    } else {
                        colors.scrollbar
                    }));
                }
            }
        }
        quads
    }

    fn take_thumb(&mut self, position: gpui::Point<Pixels>) -> bool {
        let held = self.list.scrollers.iter().rev().find_map(|scroller| {
            Axis::BOTH.into_iter().find_map(|axis| {
                let thumb = Thumb::new(scroller, axis, self.scroll_of(scroller.node))?;
                let grab = thumb.grab(position)?;
                Some(HeldThumb {
                    id: scroller.id,
                    axis,
                    grab,
                })
            })
        });
        self.pointer.thumb = held;
        held.is_some()
    }

    fn drag_thumb(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(HeldThumb { id, axis, grab }) = self.pointer.thumb else {
            return;
        };
        let scroller = self.list.scrollers.iter().find(|found| found.id == id);
        let moved = scroller.and_then(|scroller| {
            let offset = self.scroll_of(scroller.node);
            let thumb = Thumb::new(scroller, axis, offset)?;
            let offset = axis.with(offset, thumb.offset(position, grab));
            Some((scroller.node, offset))
        });
        match moved {
            Some((node, offset)) if self.tree.get(id).is_some() => {
                if self.scroll_to(id, offset) {
                    self.tell_scroll(node, cx);
                }
            }
            _ => self.pointer.thumb = None,
        }
        cx.notify();
    }

    /// Tells the guest where an element is scrolled to, which scripts read at any time.
    fn tell_scroll(&self, node: NodeId, cx: &mut Context<Self>) {
        let offset = self.scroll_of(node);
        let mut event = DomEvent::new("scroll", node);
        event.details.insert("scrollTop".into(), offset.y.into());
        event.details.insert("scrollLeft".into(), offset.x.into());
        self.send(event, cx);
    }

    /// Keys reach the plugin before they do anything in a field, as in a browser. What the plugin
    /// prevents still happens, because its answer would come too late.
    pub(crate) fn follow_keys(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let view = cx.weak_entity();
        let handle = window.window_handle();
        cx.intercept_keystrokes(move |event: &KeystrokeEvent, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    view.key_pressed(&event.keystroke, window, cx)
                });
            }
        })
    }

    fn key_target(&self, window: &Window, cx: &App) -> Option<NodeId> {
        if let Some(field) = self.fields.focused(window, cx) {
            return Some(field);
        }
        if !self.focus.is_focused(window) {
            return None;
        }
        let focused = self.document.read(cx).interaction().focused;
        Some(focused.unwrap_or(self.root))
    }

    fn key_details(key: &Keystroke) -> Map<String, Value> {
        let mut details = Map::new();
        details.insert("key".into(), key_name(key).into());
        details.insert("code".into(), key_code(key).into());
        modifiers(&mut details, key.modifiers);
        details
    }

    fn key_pressed(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        // GPUI tells of a modifier by itself when it is let go.
        if key.is_modifier_key() {
            return;
        }
        if key.key == "escape" && self.pointer.drag.is_some() {
            self.end_drag(
                window.mouse_position(),
                key.modifiers,
                DragEnd::Cancelled,
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        let Some(node) = self.key_target(window, cx) else {
            return;
        };
        let details = Self::key_details(key);
        self.send_if_heard("keydown", node, &details, cx);
        let is_plain = !key.modifiers.modified();
        let is_field = self.fields.editor(node).is_some();
        let has_own_enter = self
            .document
            .read(cx)
            .document()
            .element(node)
            .is_some_and(|element| element.attribute("data-enter") == Some("plugin"));
        match key.key.as_str() {
            "enter" if self.fields.is_one_line(node) => {
                self.tell_change(node, cx);
                self.submit_form(node, cx);
                // One line has no place for a line break.
                cx.stop_propagation();
            }
            // The plugin answers with what the key did.
            "enter" if has_own_enter && is_field => cx.stop_propagation(),
            "enter" | "space" if is_plain && !is_field => {
                let element = self.document.read(cx).document().element(node);
                let is_pressable = element.is_some_and(|element| {
                    matches!(&*element.tag, "button" | "summary")
                        || (&*element.tag == "a" && key.key == "enter")
                });
                if is_pressable {
                    self.click(node, Map::new(), 1, cx);
                    cx.stop_propagation();
                }
            }
            "tab"
                if !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                    && self.focus_next(node, key.modifiers.shift, window, cx) =>
            {
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    /// Enter in a field sends the form around it, if a plugin made one.
    fn submit_form(&self, field: NodeId, cx: &mut Context<Self>) {
        let document = self.document.read(cx).document();
        let is_form = |node: &NodeId| {
            document
                .element(*node)
                .is_some_and(|element| &*element.tag == "form")
        };
        if let Some(form) = self.path(field, cx).into_iter().find(is_form) {
            self.send_if_heard("submit", form, &Map::new(), cx);
        }
    }

    /// Moves the focus to the next element that takes it.
    fn focus_next(
        &mut self,
        from: NodeId,
        is_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let document = self.document.read(cx).document();
        let nodes = document.descendants(self.root).map(|(node, _)| node);
        let mut focusable: Vec<NodeId> = nodes
            .filter(|node| {
                let is_skipped = document
                    .element(*node)
                    .is_none_or(|element| element.attribute("tabindex") == Some("-1"));
                !is_skipped
                    && self.focusable(*node, cx) == Some(*node)
                    && self.area_of(*node).is_some()
                    && !self.is_own_control(*node)
            })
            .collect();
        if is_back {
            focusable.reverse();
        }
        let position = focusable.iter().position(|node| *node == from);
        let next = match position {
            Some(position) => focusable.get(position + 1),
            None => focusable.first(),
        };
        let Some(next) = next.copied() else {
            return false;
        };
        match self.fields.editor(next) {
            Some(editor) => {
                let focus = editor.focus_handle(cx);
                window.focus(&focus, cx);
            }
            None => {
                window.focus(&self.focus, cx);
                self.focus_node(Some(next), true, cx);
            }
        }
        cx.notify();
        true
    }

    fn key_released(&self, event: &KeyUpEvent, window: &Window, cx: &mut Context<Self>) {
        if let Some(node) = self.key_target(window, cx) {
            let details = Self::key_details(&event.keystroke);
            self.send_if_heard("keyup", node, &details, cx);
        }
    }

    pub(crate) fn field_edited(&mut self, node: NodeId, text: String, cx: &mut Context<Self>) {
        if !self.fields.edited(node, &text) {
            return;
        }
        let selection = self.fields.selection(node, cx);
        self.document.update(cx, |document, cx| {
            document.edit_value(node, text, selection, cx);
        });
    }

    pub(crate) fn field_selected(&mut self, node: NodeId, cx: &mut Context<Self>) {
        if let Some(selection) = self.fields.selection(node, cx) {
            self.document
                .update(cx, |document, cx| document.select(node, selection, cx));
        }
    }

    pub(crate) fn field_focused(&mut self, node: NodeId, cx: &mut Context<Self>) {
        self.fields.focus_gained(node);
        self.focus_node(Some(node), true, cx);
    }

    pub(crate) fn field_blurred(&mut self, node: NodeId, cx: &mut Context<Self>) {
        self.tell_change(node, cx);
        if self.document.read(cx).interaction().focused == Some(node) {
            self.focus_node(None, false, cx);
        }
    }

    fn tell_change(&mut self, node: NodeId, cx: &mut Context<Self>) {
        if let Some(text) = self.fields.take_change(node) {
            let mut event = DomEvent::new("change", node);
            event.value = Some(text);
            self.send(event, cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.selection.text(&self.tree);
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Registers what the view listens to, for the frame that is painted.
    pub(crate) fn listen(view: &Entity<Self>, hitbox: &Hitbox, window: &mut Window, cx: &App) {
        let this = view.read(cx);
        if hitbox.is_hovered(window) {
            let (position, targets) = (window.mouse_position(), &this.list.targets);
            let (x, y) = (position.x.into(), position.y.into());
            let mut targets = targets.iter().rev();
            if let Some(target) = targets.find(|target| target.area.contains(x, y)) {
                let text = target.text.map(|_| gpui::CursorStyle::IBeam);
                if let Some(cursor) = target.cursor.or(text) {
                    window.set_cursor_style(cursor, hitbox);
                }
            }
        }
        window.on_mouse_event({
            let (view, hitbox) = (view.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let is_over = hitbox.is_hovered(window);
                    view.update(cx, |view, cx| view.mouse_moved(event, is_over, window, cx));
                }
            }
        });
        window.on_mouse_event({
            let (view, hitbox) = (view.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    view.update(cx, |view, cx| view.mouse_pressed(event, window, cx));
                    // What a menu here has is for the plugin to say, and not for the note around.
                    if event.button == MouseButton::Right {
                        cx.stop_propagation();
                    }
                }
            }
        });
        window.on_mouse_event({
            let (view, hitbox) = (view.clone(), hitbox.clone());
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let is_over = hitbox.is_hovered(window);
                    view.update(cx, |view, cx| {
                        view.mouse_released(event, is_over, cx);
                        let end = DragEnd::Released { is_over };
                        view.end_drag(event.position, event.modifiers, end, window, cx);
                    });
                }
            }
        });
        window.on_mouse_event({
            let (view, hitbox) = (view.clone(), hitbox.clone());
            move |event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    view.update(cx, |view, cx| view.wheel_turned(event, cx));
                }
            }
        });
        window.on_key_event({
            let view = view.clone();
            move |event: &KeyUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    view.update(cx, |view, cx| view.key_released(event, window, cx));
                }
            }
        });
        window.on_action(std::any::TypeId::of::<Copy>(), {
            let view = view.clone();
            move |_, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    view.update(cx, |view, cx| view.copy(cx));
                }
            }
        });
        window.on_action(std::any::TypeId::of::<SelectAll>(), {
            let view = view.clone();
            move |_, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    view.update(cx, |view, cx| {
                        view.selection.select_all(&view.tree);
                        cx.notify();
                    });
                }
            }
        });
    }
}
