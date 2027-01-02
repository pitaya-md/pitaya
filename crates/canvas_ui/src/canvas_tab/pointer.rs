use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, PinchEvent, Pixels, Point,
    ScrollEvent, Window, px,
};
use json_canvas::{Area, Arrow, Content, Side};
use markdown_ui::{LinkTarget, OpenLink};
use ui::Camera;
use vault::VaultPath;
use workspace::{OpenIn, Workspace};

use super::{
    CanvasTab,
    cards::{file_of, label_size, subpath_of},
    page::LABELS_FROM,
};

const LINE_HEIGHT: Pixels = px(20.);
/// How far the pointer goes before a click is a drag.
const CLICK_SPACE: f64 = 4.;

/// How near to a border or an arrow the pointer has to be, on the screen.
const NEAR: f64 = 6.;
/// The dots that arrows start from.
pub(super) const DOT: f64 = 5.;
const NEAR_DOT: f64 = 9.;
/// A card smaller than this on the screen has no dots and no borders to drag.
const LEAST_HELD: f64 = 40.;
const LEAST_SIZE: (f64, f64) = (60., 40.);
/// How many straight pieces stand for a curve.
const PIECES: usize = 24;

type Place = (f64, f64);

/// What the left button does while it is down.
pub(super) struct Gesture {
    from: Point<Pixels>,
    last: Point<Pixels>,
    hit: Option<Hit>,
    clicks: usize,
    /// Whether the card was the only selected one before.
    was_chosen: bool,
    /// Whether more than one thing can be selected.
    adds: bool,
    pub drag: Drag,
    pub is_drag: bool,
}

pub(super) enum Drag {
    Pan,
    /// Nodes and where they were.
    Move(Vec<(usize, Area)>),
    Resize((usize, Area), Sides),
    Arrow {
        node: usize,
        side: Side,
        to: Place,
    },
    /// Selects what is between two places.
    Select(Place, Place),
}

/// Which borders move: -1 for the left and the top one, 1 for the right and the bottom one.
pub(super) type Sides = (i8, i8);

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Card(usize),
    /// The name above a card.
    Name(usize),
    /// A dot on a side of a card.
    Dot(usize, Side),
    Border(usize, Sides),
    /// The name or the border of a group.
    Group(usize),
    Edge(usize),
}

impl Hit {
    pub fn node(self) -> Option<usize> {
        match self {
            Self::Card(node)
            | Self::Name(node)
            | Self::Dot(node, _)
            | Self::Border(node, _)
            | Self::Group(node) => Some(node),
            Self::Edge(_) => None,
        }
    }
}

impl CanvasTab {
    /// Where a node is in the window.
    pub(super) fn bounds_of(&self, node: usize) -> Bounds<Pixels> {
        let camera = self.shown_part();
        let [left, top, right, bottom] = self.canvas.nodes[node].area.sides();
        Bounds::from_corners(
            self.view.origin + camera.shown((left, top)),
            self.view.origin + camera.shown((right, bottom)),
        )
    }

    fn hit(&self, position: Point<Pixels>, may_edit: bool) -> Option<Hit> {
        let held = self.held(position).filter(|_| may_edit);
        held.or_else(|| self.card_at(position))
            .or_else(|| self.edge_at(position).filter(|_| may_edit))
            .or_else(|| self.group_at(position).filter(|_| may_edit))
    }

    fn is_group(&self, node: usize) -> bool {
        matches!(self.canvas.nodes[node].content, Content::Group { .. })
    }

    /// The dots of the card under the pointer, and the borders of the one that is selected.
    fn held(&self, position: Point<Pixels>) -> Option<Hit> {
        let mut sides = Side::ALL.into_iter();
        if let Some(node) = self.dotted()
            && let Some(side) =
                sides.find(|side| (position - self.dot(node, *side)).magnitude() <= NEAR_DOT)
        {
            return Some(Hit::Dot(node, side));
        }
        let node = self.chosen_node().filter(|node| self.is_large(*node))?;
        let sides = border_at(self.bounds_of(node), position)?;
        Some(Hit::Border(node, sides))
    }

    fn is_large(&self, node: usize) -> bool {
        let size = self.bounds_of(node).size;
        f64::from(size.width.min(size.height)) >= LEAST_HELD
    }

    /// The card that shows the dots: the one under the pointer, or else the one that is selected.
    pub(super) fn dotted(&self) -> Option<usize> {
        let is_card = |node: &usize| !self.is_group(*node) && self.is_large(*node);
        let hovered = self.hovered.and_then(Hit::node).filter(is_card);
        hovered.or_else(|| self.chosen_node().filter(is_card))
    }

    /// Where the dot on a side of a card is in the window.
    pub(super) fn dot(&self, node: usize, side: Side) -> Point<Pixels> {
        let place = side.of(&self.canvas.nodes[node].area);
        self.view.origin + self.shown_part().shown(place)
    }

    fn card_at(&self, position: Point<Pixels>) -> Option<Hit> {
        let camera = self.shown_part();
        let place = camera.scene(position, self.view);
        let name = f64::from(label_size(camera.zoom) * 1.8) / camera.zoom;
        let nodes = self.canvas.nodes.iter().enumerate().rev();
        let mut cards = nodes.filter(|(_, node)| !matches!(node.content, Content::Group { .. }));
        cards.find_map(|(index, node)| {
            if node.area.contains(place) {
                return Some(Hit::Card(index));
            }
            let has_name = matches!(node.content, Content::File { .. } | Content::Link(_));
            let above = Area {
                y: node.area.y - name,
                height: name,
                ..node.area
            };
            (has_name && above.contains(place)).then_some(Hit::Name(index))
        })
    }

    fn edge_at(&self, position: Point<Pixels>) -> Option<Hit> {
        let camera = self.shown_part();
        let place = camera.scene(position, self.view);
        let near = NEAR / camera.zoom;
        let edges = self.canvas.edges.iter().enumerate().rev();
        let mut edges = edges.filter(|(_, edge)| !edge.id.is_empty());
        let in_view = self.in_view(camera);
        let found = edges.find(|(_, edge)| {
            let arrow = self.canvas.arrow(edge);
            let [left, top, right, bottom] = arrow.bounds();
            let is_around = (left - near..=right + near).contains(&place.0)
                && (top - near..=bottom + near).contains(&place.1);
            is_around && is_near(&arrow, place, near)
                || edge.label.as_ref().is_some_and(|label| {
                    let middle = self.label_place(&arrow, &in_view);
                    middle.is_some_and(|middle| is_on_label(label, middle, place, camera.zoom))
                })
        });
        found.map(|(index, _)| Hit::Edge(index))
    }

    fn group_at(&self, position: Point<Pixels>) -> Option<Hit> {
        let name = label_size(self.shown_part().zoom) * 1.8;
        let mut groups = (0..self.canvas.nodes.len()).rev();
        let found = groups.find(|node| {
            if !self.is_group(*node) {
                return false;
            }
            let bounds = self.bounds_of(*node);
            let mut above = bounds;
            above.origin.y -= name;
            above.size.height = name;
            above.contains(&position) || border_at(bounds, position).is_some()
        });
        found.map(Hit::Group)
    }

    /// The node that is the only one selected.
    pub(super) fn chosen_node(&self) -> Option<usize> {
        let mut selected = self.selected.iter();
        let (Some(id), None) = (selected.next(), selected.next()) else {
            return None;
        };
        self.canvas.nodes.iter().position(|node| node.id == *id)
    }

    pub(super) fn on_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_writing(cx);
        self.focus.focus(window, cx);
        let may_edit = self.may_edit(cx);
        let hit = self.hit(event.position, may_edit);
        let adds = event.modifiers.shift;
        let id = match hit {
            Some(Hit::Edge(edge)) => Some(self.canvas.edges[edge].id.clone()),
            hit => hit
                .and_then(Hit::node)
                .map(|node| self.canvas.nodes[node].id.clone()),
        };
        let was_chosen =
            self.selected.len() == 1 && id.as_ref().is_some_and(|id| self.selected.contains(id));
        if let Some(id) = id {
            match self.selected.contains(&id) {
                true if adds => {
                    self.selected.remove(&id);
                }
                true => {}
                false => {
                    if !adds {
                        self.selected.clear();
                    }
                    self.selected.insert(id);
                }
            }
        }
        self.active = None;
        let place = self.shown_part().scene(event.position, self.view);
        let drag = match hit {
            _ if !may_edit => Drag::Pan,
            Some(Hit::Dot(node, side)) => Drag::Arrow {
                node,
                side,
                to: place,
            },
            Some(Hit::Border(node, sides)) => {
                Drag::Resize((node, self.canvas.nodes[node].area), sides)
            }
            Some(Hit::Card(_) | Hit::Name(_) | Hit::Group(_)) => {
                Drag::Move(self.moving(&self.selected))
            }
            None if adds => Drag::Select(place, place),
            Some(Hit::Edge(_)) | None => Drag::Pan,
        };
        self.gesture = Some(Gesture {
            from: event.position,
            last: event.position,
            hit,
            clicks: event.click_count,
            was_chosen,
            adds,
            drag,
            is_drag: false,
        });
        cx.notify();
    }

    pub(super) fn on_move(
        &mut self,
        event: &MouseMoveEvent,
        is_over: bool,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) && self.gesture.is_some() {
            self.give_up_drag();
            cx.notify();
        }
        let camera = self.shown_part();
        let Some(gesture) = &mut self.gesture else {
            let may_edit = self.may_edit(cx);
            let hovered = is_over.then(|| self.hit(event.position, may_edit));
            let hovered = hovered.flatten();
            if self.hovered != hovered {
                self.hovered = hovered;
                cx.notify();
            }
            return;
        };
        gesture.is_drag |= (event.position - gesture.from).magnitude() > CLICK_SPACE;
        if !gesture.is_drag {
            return;
        }
        let by = event.position - std::mem::replace(&mut gesture.last, event.position);
        let whole = event.position - gesture.from;
        let whole = [whole.x, whole.y].map(|side| f64::from(side) / camera.zoom);
        let place = camera.scene(event.position, self.view);
        match &mut gesture.drag {
            Drag::Pan => return self.look(Some(camera.moved(by)), cx),
            Drag::Move(nodes) => {
                for (node, before) in nodes {
                    let area = &mut self.canvas.nodes[*node].area;
                    area.x = (before.x + whole[0]).round();
                    area.y = (before.y + whole[1]).round();
                }
                self.hold_still(camera);
            }
            Drag::Resize((node, before), sides) => {
                self.canvas.nodes[*node].area = resized(*before, *sides, whole);
                self.hold_still(camera);
            }
            Drag::Arrow { to, .. } | Drag::Select(_, to) => *to = place,
        }
        cx.notify();
    }

    /// A canvas that shows whole would move against the pointer.
    fn hold_still(&mut self, camera: Camera) {
        self.camera = Some(camera);
    }

    /// Ends a drag without writing what it did.
    pub(super) fn give_up_drag(&mut self) -> bool {
        let Some(gesture) = self.gesture.take() else {
            return false;
        };
        match gesture.drag {
            Drag::Move(nodes) => {
                for (node, before) in nodes {
                    self.canvas.nodes[node].area = before;
                }
            }
            Drag::Resize((node, before), _) => self.canvas.nodes[node].area = before,
            Drag::Pan | Drag::Arrow { .. } | Drag::Select(..) => {}
        }
        gesture.is_drag
    }

    pub(super) fn on_release(
        &mut self,
        position: Point<Pixels>,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        cx.notify();
        if gesture.is_drag {
            return self.finish_drag(gesture, position, cx);
        }
        let Some(hit) = gesture.hit else {
            if !gesture.adds {
                self.selected.clear();
            }
            if gesture.clicks == 2 {
                let place = self.shown_part().scene(position, self.view);
                self.add_card(Some(place), window, cx);
            }
            return;
        };
        if gesture.adds {
            return;
        }
        if let Some(id) = hit.node().map(|node| &self.canvas.nodes[node].id) {
            self.selected.retain(|selected| selected == id);
        }
        match hit {
            Hit::Name(node) => self.open(node, in_new_tab, window, cx),
            Hit::Edge(edge) if gesture.clicks > 1 => self.name_edge(edge, window, cx),
            Hit::Group(node) | Hit::Border(node, _)
                if gesture.clicks > 1 && self.is_group(node) =>
            {
                self.name_group(node, window, cx);
            }
            Hit::Card(node) if gesture.clicks > 1 || in_new_tab => {
                self.open_or_write(node, in_new_tab, window, cx);
            }
            // The first click is for the card, and the next one for what is in it.
            Hit::Card(node) if gesture.was_chosen || !self.may_edit(cx) => {
                self.active = Some(self.canvas.nodes[node].id.clone());
            }
            _ => {}
        }
    }

    fn finish_drag(&mut self, gesture: Gesture, position: Point<Pixels>, cx: &mut Context<Self>) {
        match gesture.drag {
            Drag::Pan => {}
            Drag::Move(nodes) => self.keep_places(&nodes, cx),
            Drag::Resize(node, _) => self.keep_places(&[node], cx),
            Drag::Arrow { node, side, .. } => {
                let Some(Hit::Card(other) | Hit::Name(other)) = self.card_at(position) else {
                    return;
                };
                if other != node {
                    self.connect((node, side), (other, self.side_near(other, position)), cx);
                }
            }
            Drag::Select(from, to) => {
                let (left, right) = (from.0.min(to.0), from.0.max(to.0));
                let (top, bottom) = (from.1.min(to.1), from.1.max(to.1));
                let nodes = self.canvas.nodes.iter().filter(|node| {
                    let area = &node.area;
                    match node.content {
                        // A group is often all around what the person wants.
                        Content::Group { .. } => {
                            left <= area.x
                                && top <= area.y
                                && right >= area.right()
                                && bottom >= area.bottom()
                        }
                        _ => {
                            area.x < right
                                && area.right() > left
                                && area.y < bottom
                                && area.bottom() > top
                        }
                    }
                });
                self.selected.extend(nodes.map(|node| node.id.clone()));
            }
        }
    }

    fn side_near(&self, node: usize, position: Point<Pixels>) -> Side {
        let away = |side: &Side| (position - self.dot(node, *side)).magnitude();
        let sides = Side::ALL.into_iter();
        let nearest = sides.min_by(|one, other| away(one).total_cmp(&away(other)));
        nearest.unwrap_or(Side::Left)
    }

    /// What a double click on a card does.
    pub(super) fn open_or_write(
        &mut self,
        node: usize,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.canvas.nodes[node].content {
            Content::Text(_) => self.write_in(node, window, cx),
            Content::Group { .. } => self.name_group(node, window, cx),
            _ => self.open(node, in_new_tab, window, cx),
        }
    }

    pub(super) fn on_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((file, _)) = self.file_at(event.position, cx) else {
            return;
        };
        let (workspace, position) = (self.workspace.clone(), event.position);
        window.defer(cx, move |window, cx| {
            let show = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                workspace.show_file_menu(&file, position, window, cx);
            };
            workspace.update(cx, show).ok();
        });
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(LINE_HEIGHT);
        if event.modifiers.platform || event.modifiers.control {
            let factor = (f64::from(delta.y) / 200.).exp();
            self.zoom_by(factor, Some(event.position), cx);
        } else {
            self.look(Some(self.shown_part().moved(delta)), cx);
        }
        cx.stop_propagation();
    }

    pub(super) fn on_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1. + f64::from(event.delta), Some(event.position), cx);
    }

    /// The file under the pointer, when the vault has it, and where its card is.
    pub(super) fn file_at(
        &self,
        position: Point<Pixels>,
        cx: &gpui::App,
    ) -> Option<(VaultPath, Bounds<Pixels>)> {
        let node = self.card_at(position)?.node()?;
        let (path, _) = file_of(&self.canvas.nodes[node])?;
        self.modified(&path, cx)?;
        Some((path, self.bounds_of(node)))
    }

    /// Opens what a card stands for: its file, or its address in the browser.
    fn open(&self, node: usize, in_new_tab: bool, window: &Window, cx: &mut Context<Self>) {
        let node = &self.canvas.nodes[node];
        let workspace = self.workspace.clone();
        if let Content::Link(address) = &node.content {
            let target = LinkTarget::Destination(address.clone());
            // Without a scheme it would lead to a file of the vault.
            if markdown_ui::address_scheme(address).is_none() {
                return;
            }
            let from = self.path(cx).clone();
            window.defer(cx, move |window, cx| {
                let link = OpenLink { target, in_new_tab };
                let open = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                    workspace.open_link_here(from, link, window, cx);
                };
                workspace.update(cx, open).ok();
            });
            return;
        }
        let Some((path, subpath)) = file_of(node) else {
            return;
        };
        if self.modified(&path, cx).is_none() {
            return;
        }
        let place = match in_new_tab {
            true => OpenIn::NewTab,
            false => OpenIn::ActiveTab,
        };
        let subpath = subpath.map(str::to_owned);
        window.defer(cx, move |window, cx| {
            let open = |workspace: &mut Workspace, cx: &mut Context<Workspace>| match subpath {
                Some(subpath) if path.is_markdown() => {
                    let target = LinkTarget::Note {
                        name: path.as_str().to_owned(),
                        subpath: Some(subpath_of(&subpath)),
                    };
                    workspace.open_link_here(path, OpenLink { target, in_new_tab }, window, cx);
                }
                Some(subpath) => workspace.open_subpath(path, subpath, place, window, cx),
                None => workspace.open_path_in(place, path, None, window, cx),
            };
            workspace.update(cx, open).ok();
        });
    }
}

/// The borders that are at a place, both of them at a corner.
fn border_at(bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<Sides> {
    let near = px(NEAR as f32);
    if !bounds.dilate(near).contains(&position) {
        return None;
    }
    let side = |place: Pixels, from: Pixels, to: Pixels| {
        if (place - from).abs() <= near {
            -1
        } else {
            i8::from((place - to).abs() <= near)
        }
    };
    let across = side(position.x, bounds.left(), bounds.right());
    let down = side(position.y, bounds.top(), bounds.bottom());
    ((across, down) != (0, 0)).then_some((across, down))
}

fn resized(before: Area, (across, down): Sides, [x, y]: [f64; 2]) -> Area {
    let length = |before: f64, side: i8, by: f64, least: f64| {
        let length = before + f64::from(side) * by;
        // A card that was smaller before can stay so.
        length.max(least.min(before)).round()
    };
    let mut area = before;
    if across != 0 {
        area.width = length(before.width, across, x, LEAST_SIZE.0);
    }
    if down != 0 {
        area.height = length(before.height, down, y, LEAST_SIZE.1);
    }
    if across < 0 {
        area.x = (before.right() - area.width).round();
    }
    if down < 0 {
        area.y = (before.bottom() - area.height).round();
    }
    area
}

/// Whether a place is on the text of an arrow, going by how wide letters usually are.
fn is_on_label(label: &str, middle: Place, place: Place, zoom: f64) -> bool {
    if zoom < LABELS_FROM {
        return false;
    }
    let size = f64::from(label_size(zoom)) / zoom;
    let letters = (label.chars().count() as f64 * 0.55 + 1.).min(20.);
    (place.0 - middle.0).abs() <= size * letters / 2. && (place.1 - middle.1).abs() <= size * 0.9
}

fn is_near(arrow: &Arrow, (x, y): Place, near: f64) -> bool {
    let places: Vec<_> = (0..=PIECES)
        .map(|piece| arrow.at(piece as f64 / PIECES as f64))
        .collect();
    places.array_windows().any(|[from, to]| {
        let (across, down) = (to.0 - from.0, to.1 - from.1);
        let length = across.hypot(down);
        let along = match length > 0. {
            true => ((x - from.0) * across + (y - from.1) * down) / length.powi(2),
            false => 0.,
        };
        let along = along.clamp(0., 1.);
        (from.0 + across * along - x).hypot(from.1 + down * along - y) <= near
    })
}
