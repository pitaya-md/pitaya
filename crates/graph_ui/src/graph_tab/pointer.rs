use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, PinchEvent, Pixels, Point,
    ScrollEvent, Window, px,
};
use graph::{NodeKind, Place};
use markdown_ui::{LinkTarget, OpenLink};
use tags_ui::open_tag;
use vault::VaultPath;
use workspace::{OpenIn, Workspace};

use super::{GraphTab, canvas::radius};

const LINE_HEIGHT: Pixels = px(20.);
/// How far the pointer goes before a click is a drag.
const CLICK_SPACE: f32 = 4.;
/// How far from a small node a press still means it.
const AROUND_NODE: f32 = 4.;

/// What the left button does while it is down.
pub(super) enum Gesture {
    Node {
        node: usize,
        from: Point<Pixels>,
        /// Where the node goes, once the press is a drag.
        to: Option<Place>,
    },
    Canvas {
        last: Point<Pixels>,
    },
}

impl GraphTab {
    pub(super) fn held(&self) -> Option<(usize, Place)> {
        match self.gesture {
            Some(Gesture::Node { node, to, .. }) => Some((node, to?)),
            _ => None,
        }
    }

    /// The node at a point of the window, and where it is.
    pub(super) fn node_at(&self, position: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let shown = self.shown.as_ref()?;
        let camera = self.shown_part();
        let nodes = self.places.iter().zip(&shown.references).enumerate();
        let near = nodes.filter_map(|(node, (place, references))| {
            let middle = self.view.origin + camera.shown((place.x.into(), place.y.into()));
            let away = (position - middle).magnitude() as f32;
            let radius = radius(*references, self.options.node_size, camera.zoom);
            (away <= radius + AROUND_NODE).then_some((node, middle, radius, away - radius))
        });
        let (node, middle, radius, _) = near.min_by(|a, b| a.3.total_cmp(&b.3))?;
        let size = gpui::size(px(radius * 2.), px(radius * 2.));
        Some((node, Bounds::centered_at(middle, size)))
    }

    pub(super) fn on_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        self.gesture = Some(match self.node_at(event.position) {
            Some((node, _)) => Gesture::Node {
                node,
                from: event.position,
                to: None,
            },
            None => {
                self.chosen = None;
                Gesture::Canvas {
                    last: event.position,
                }
            }
        });
        cx.notify();
    }

    pub(super) fn on_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let node = self.node_at(event.position).map(|(node, _)| node);
        let file = node.and_then(|node| self.file(node));
        self.chosen = node.filter(|_| file.is_some());
        cx.notify();
        if let Some(file) = file {
            let position = event.position;
            let workspace = self.workspace.clone();
            window.defer(cx, move |window, cx| {
                let show = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                    workspace.show_file_menu(&file, position, window, cx);
                };
                workspace.update(cx, show).ok();
            });
        }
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
        let camera = self.shown_part();
        let (x, y) = camera.scene(event.position, self.view);
        match &mut self.gesture {
            Some(Gesture::Node { from, to, .. }) => {
                let is_drag = (event.position - *from).magnitude() > CLICK_SPACE.into();
                if to.is_some() || is_drag {
                    // The view would follow the node otherwise.
                    self.camera = Some(camera);
                    *to = Some(Place::new(x as f32, y as f32));
                    cx.notify();
                }
            }
            Some(Gesture::Canvas { last }) => {
                let by = event.position - *last;
                *last = event.position;
                self.look(Some(camera.moved(by)), cx);
            }
            None => {
                let node = self.node_at(event.position).filter(|_| is_over);
                self.hover(node.map(|(node, _)| node), cx);
            }
        }
    }

    pub(super) fn hover(&mut self, node: Option<usize>, cx: &mut Context<Self>) {
        if self.hovered != node {
            self.hovered = node;
            cx.notify();
        }
    }

    pub(super) fn on_release(
        &mut self,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Gesture::Node { node, to: None, .. }) = self.gesture.take() {
            self.open(node, in_new_tab, window, cx);
        }
        cx.notify();
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(LINE_HEIGHT);
        let factor = (f64::from(delta.y) / 200.).exp();
        self.zoom_by(factor, Some(event.position), cx);
        cx.stop_propagation();
    }

    pub(super) fn on_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1. + f64::from(event.delta), Some(event.position), cx);
    }

    pub(super) fn open(
        &mut self,
        node: usize,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.file(node) {
            return self.later(window, cx, move |workspace, place, window, cx| {
                let place = match in_new_tab {
                    true => OpenIn::NewTab,
                    false => place,
                };
                workspace.open_path_in(place, path, None, window, cx);
            });
        }
        let Some(graph) = self.graph() else {
            return;
        };
        let name = graph.nodes()[node].name.to_string();
        if graph.nodes()[node].kind == NodeKind::Tag {
            return self.later(window, cx, move |workspace, _, window, cx| {
                open_tag(&name, workspace, window, cx);
            });
        }
        let mut links = graph.links().iter();
        let source = links.find(|link| link.to as usize == node);
        let source = source.and_then(|link| self.file(link.from as usize));
        let Some(source) = source else {
            return;
        };
        let target = LinkTarget::Note {
            name,
            subpath: None,
        };
        self.later(window, cx, move |workspace, place, window, cx| {
            let in_new_tab = in_new_tab || place == OpenIn::NewTab;
            let link = OpenLink { target, in_new_tab };
            workspace.open_link_here(source, link, window, cx);
        });
    }

    /// Opens something after this update, because the pane looks at the tab that it leaves. What is
    /// near a note stays beside it, so the other pane becomes the active one.
    fn later(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Workspace, OpenIn, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let workspace = self.workspace.clone();
        let beside = self.local.as_ref().map(|local| local.pane.clone());
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    let place = match beside {
                        Some(pane) => Self::leave_for(pane, workspace, window, cx),
                        None => OpenIn::ActiveTab,
                    };
                    act(workspace, place, window, cx);
                })
                .ok();
        });
    }

    /// The file under the pointer, for its preview.
    pub(super) fn file_at(&self, position: Point<Pixels>) -> Option<(VaultPath, Bounds<Pixels>)> {
        let (node, bounds) = self.node_at(position)?;
        Some((self.file(node)?, bounds))
    }
}
