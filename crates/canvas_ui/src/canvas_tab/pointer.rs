use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, PinchEvent, Pixels, Point,
    ScrollEvent, Window, px,
};
use json_canvas::Content;
use markdown_ui::{LinkTarget, OpenLink};
use vault::VaultPath;
use workspace::{OpenIn, Workspace};

use super::{
    CanvasTab,
    cards::{file_of, label_size, subpath_of},
};

const LINE_HEIGHT: Pixels = px(20.);
/// How far the pointer goes before a click is a drag.
const CLICK_SPACE: f64 = 4.;

/// What the left button does while it is down.
pub(super) struct Gesture {
    from: Point<Pixels>,
    last: Point<Pixels>,
    hit: Option<Hit>,
    clicks: usize,
    pub is_drag: bool,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Card(usize),
    /// The name above a card.
    Name(usize),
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

    fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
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
            let above = json_canvas::Area {
                y: node.area.y - name,
                height: name,
                ..node.area
            };
            (has_name && above.contains(place)).then_some(Hit::Name(index))
        })
    }

    pub(super) fn on_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        self.gesture = Some(Gesture {
            from: event.position,
            last: event.position,
            hit: self.hit(event.position),
            clicks: event.click_count,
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
        if event.pressed_button != Some(MouseButton::Left) {
            self.gesture = None;
        }
        let Some(gesture) = &mut self.gesture else {
            let hovered = is_over.then(|| self.hit(event.position)).flatten();
            if self.hovered != hovered {
                self.hovered = hovered;
                cx.notify();
            }
            return;
        };
        gesture.is_drag |= (event.position - gesture.from).magnitude() > CLICK_SPACE;
        if gesture.is_drag {
            let by = event.position - gesture.last;
            gesture.last = event.position;
            self.look(Some(self.shown_part().moved(by)), cx);
        }
    }

    pub(super) fn on_release(
        &mut self,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        cx.notify();
        if gesture.is_drag {
            return;
        }
        match gesture.hit {
            Some(Hit::Name(node)) => self.open(node, in_new_tab, window, cx),
            Some(Hit::Card(node)) if gesture.clicks > 1 || in_new_tab => {
                self.open(node, in_new_tab, window, cx);
            }
            Some(Hit::Card(node)) => self.active = Some(self.canvas.nodes[node].id.clone()),
            None => self.active = None,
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
        let (Hit::Card(node) | Hit::Name(node)) = self.hit(position)?;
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
