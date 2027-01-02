//! The drawing for people who do not see it: a list with every shape and its text.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use drawing::{PartKind, Sheet};
use gpui::{
    App, Context, EntityId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
    accesskit::{Action, ActionData, Node, NodeId, Rect, Role},
    div,
    prelude::FluentBuilder,
};
use language::{Text, tr};
use ui::spoken;

use super::{DrawingBoard, Tool, bar::tool_name};
use crate::{
    view::spoken_title,
    words::{clean, sort_as_read},
};

/// What a screen reader hears of one version of the drawing.
pub(super) struct Told {
    version: u64,
    parts: Rc<[Part]>,
    /// The shape that was selected alone last, and the one before. A reader that loses the place
    /// where it was would tell the whole window again.
    alone: [Option<String>; 2],
}

struct Part {
    id: String,
    node: NodeId,
    words: SharedString,
    is_locked: bool,
    area: [f64; 4],
}

fn name(kind: PartKind) -> Text {
    match kind {
        PartKind::Rectangle => tr!("Rectangle"),
        PartKind::Diamond => tr!("Diamond"),
        PartKind::Ellipse => tr!("Ellipse"),
        PartKind::Line => tr!("Line"),
        PartKind::Arrow => tr!("Arrow"),
        PartKind::Freehand => tr!("Freehand line"),
        PartKind::Text => tr!("Text"),
        PartKind::Picture => tr!("Picture"),
        PartKind::Frame => tr!("Frame"),
        PartKind::WebPage => tr!("Web page"),
    }
}

fn tell(sheet: &Sheet, board: EntityId) -> Vec<Part> {
    let mut described = sheet.described();
    sort_as_read(&mut described, |part| part.area);
    let names: HashMap<_, _> = described
        .iter()
        .map(|part| (part.id, part.text.unwrap_or(name(part.kind).as_str())))
        .collect();
    let parts = described.iter().map(|part| {
        let shape = name(part.kind);
        let mut words = match part.ends.map(|end| names.get(end?)) {
            [Some(start), Some(end)] => tr!("{shape} from {start} to {end}"),
            [Some(start), None] => tr!("{shape} from {start}"),
            [None, Some(end)] => tr!("{shape} to {end}"),
            [None, None] => shape.to_string(),
        };
        if let Some(text) = part.text {
            words.extend([": ", text]);
        }
        let mut words = clean(&words);
        if part.is_locked {
            words = tr!("{words}, locked");
        }
        let mut node = DefaultHasher::new();
        (board, part.id).hash(&mut node);
        Part {
            node: NodeId(node.finish()),
            id: part.id.to_owned(),
            words: words.into(),
            is_locked: part.is_locked,
            area: part.area,
        }
    });
    parts.collect()
}

impl DrawingBoard {
    /// How the board is called. Its title alone would not say what it is.
    pub(super) fn spoken_name(&self) -> SharedString {
        clean(&spoken_title(self.sheet.title())).into()
    }

    /// The shapes in their places, where nobody sees them and the pointer goes through. A reader
    /// can go from one to the next and select it.
    pub(super) fn told(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let camera = self.camera.filter(|_| window.is_a11y_active())?;
        let version = self.sheet_version;
        if self.told.as_ref().map(|told| told.version) != Some(version) {
            let parts = tell(&self.sheet, cx.entity_id()).into();
            let alone = self.told.take().map(|told| told.alone);
            self.told = Some(Told {
                version,
                parts,
                alone: alone.unwrap_or_default(),
            });
        }
        let told = self.told.as_mut()?;
        let parts = told.parts.clone();
        let board = cx.weak_entity();
        let select = |part: &Part| {
            let (board, id) = (board.clone(), part.id.clone());
            move |_: Option<&ActionData>, window: &mut Window, cx: &mut App| {
                board
                    .update(cx, |board, cx| board.select_told(&id, window, cx))
                    .ok();
            }
        };
        for part in parts.iter().filter(|part| !part.is_locked) {
            window.on_a11y_action(part.node, Action::Click, select(part));
        }
        let is_selected = |part: &Part| self.selected.contains(&part.id);
        let selected: Vec<_> = parts.iter().map(is_selected).collect();
        let count = selected.iter().filter(|is_selected| **is_selected).count();
        let only = selected.iter().position(|is_selected| *is_selected);
        let only = only.filter(|_| count == 1);
        if let Some(index) = only
            && told.alone[0].as_ref() != Some(&parts[index].id)
        {
            told.alone.swap(0, 1);
            told.alone[0] = Some(parts[index].id.clone());
        }
        // Only a real element can stand for the focus. The others have none, which keeps the board
        // fast with a thousand of them.
        let is_real = |part: &Part| told.alone.iter().flatten().any(|id| *id == part.id);
        let real: Vec<_> = parts.iter().map(is_real).collect();
        let items: Vec<_> = (0..parts.len())
            .filter(|index| real[*index])
            .map(|index| {
                let part = &parts[index];
                let [left, top, right, bottom] = part.area;
                let from = camera.shown((left, top));
                let to = camera.shown((right, bottom));
                div()
                    .id(SharedString::from(part.id.clone()))
                    .absolute()
                    .left(from.x)
                    .top(from.y)
                    .w(to.x - from.x)
                    .h(to.y - from.y)
                    .role(Role::ListBoxOption)
                    .aria_label(part.words.clone())
                    .aria_position_in_set(index + 1)
                    .aria_size_of_set(parts.len())
                    .aria_selected(selected[index])
                    .when(only == Some(index), |item| item.aria_active_descendant())
                    .when(!part.is_locked, |item| {
                        item.on_a11y_action(Action::Click, select(part))
                    })
            })
            .collect();
        let (origin, scale) = (self.view.origin, f64::from(window.scale_factor()));
        let list = div()
            .id("drawing-shapes")
            .absolute()
            .size_full()
            .role(Role::ListBox)
            .aria_label(tr!("Shapes"))
            .a11y_synthetic_children(move |builder| {
                for (index, part) in parts.iter().enumerate() {
                    if real[index] {
                        continue;
                    }
                    let mut node = Node::new(Role::ListBoxOption);
                    node.set_label(part.words.as_ref());
                    node.set_position_in_set(index + 1);
                    node.set_size_of_set(parts.len());
                    node.set_selected(selected[index]);
                    if !part.is_locked {
                        node.add_action(Action::Click);
                    }
                    let [left, top, right, bottom] = part.area;
                    let shown = |place| (origin + camera.shown(place)).map(f64::from);
                    let (from, to) = (shown((left, top)), shown((right, bottom)));
                    node.set_bounds(Rect {
                        x0: from.x * scale,
                        y0: from.y * scale,
                        x1: to.x * scale,
                        y1: to.y * scale,
                    });
                    builder.push_child(part.node, node);
                }
            })
            .children(items);
        let selection = (count > 1).then(|| spoken("selection", tr!("{count} selected")));
        // Back at Select, the new shape is selected and told.
        let tool = tool_name(self.tool).filter(|_| self.tool != Tool::Select);
        let told = div().absolute().size_full().child(list);
        Some(
            told.children(selection)
                .children(tool.map(|tool| spoken("tool", tool))),
        )
    }

    fn select_told(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.choose(Tool::Select, cx);
        self.selected = self.with_rest(&HashSet::from([id.to_owned()]));
        if let (Some(camera), Some(middle)) = (self.camera, self.sheet.middle(id)) {
            let middle = self.view.origin + camera.shown(middle);
            if !self.view.contains(&middle) {
                self.camera = Some(camera.moved(self.view.center() - middle));
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }
}
