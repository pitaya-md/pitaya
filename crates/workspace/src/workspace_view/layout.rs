use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, CursorStyle, DragMoveEvent, Entity, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use language::tr;
use ui::{Separator, Toast, ToastKind, rems_from_px};

use super::{
    Workspace,
    top_bar::{TOP_BAR_HEIGHT, has_plain_page},
};
use crate::{
    drop_place::Edge,
    pane::{DraggedTab, Pane, TabId, new_id},
    pane_tree::{PaneId, PaneTree, SplitDirection, SplitSide},
};

const NARROWEST_PANE: Pixels = px(160.);
const LOWEST_PANE: Pixels = px(120.);

impl Workspace {
    pub(crate) fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    pub(super) fn split(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.pane().read(cx).copy_of_active(cx) else {
            return;
        };
        if !self.has_room(direction) {
            let toast = Toast::new(ToastKind::Info, tr!("There is no room for another pane"));
            return self.show_toast(toast, cx);
        }
        let pane = self.add_split(direction, SplitSide::After, window, cx);
        pane.update(cx, |pane, cx| pane.adopt(tab, None, window, cx));
    }

    /// Whether both halves of the active pane are large enough to read and write in.
    pub(super) fn has_room(&self, direction: SplitDirection) -> bool {
        let Some((width, height)) = self.layout.share_of(&self.active_pane) else {
            return true;
        };
        let (length, share, least) = match direction {
            SplitDirection::Horizontal => (self.bounds.size.width, width, NARROWEST_PANE),
            SplitDirection::Vertical => (self.bounds.size.height, height, LOWEST_PANE),
        };
        length == Pixels::ZERO || length * share / 2. >= least
    }

    /// Makes an empty pane next to the active one, which is the active one then.
    pub(super) fn add_split(
        &mut self,
        direction: SplitDirection,
        side: SplitSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Pane> {
        let id = PaneId(new_id().into());
        let vault = self.vault.clone();
        let workspace = cx.weak_entity();
        let pane = cx.new(|cx| Pane::new(id.clone(), vault, workspace, window, cx));
        self.layout
            .split(&self.active_pane, id.clone(), direction, side);
        self.add_pane(id.clone(), pane.clone(), window, cx);
        self.active_pane = id;
        pane
    }

    pub(super) fn next_pane(&self) -> Option<PaneId> {
        let panes = self.layout.panes();
        let index = panes.iter().position(|pane| **pane == self.active_pane)?;
        let next = panes[(index + 1) % panes.len()];
        (*next != self.active_pane).then(|| next.clone())
    }

    /// Gives a tab a pane of its own at the edge of `beside`.
    pub(super) fn split_off(
        &mut self,
        DraggedTab { pane: from, tab }: &DraggedTab,
        beside: &PaneId,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((source, _)) = self.panes.get(from) else {
            return;
        };
        let source = source.read(cx);
        let is_alone = from == beside && source.tabs().count() == 1;
        if is_alone || source.tab(tab).is_none() || !self.panes.contains_key(beside) {
            return;
        }
        self.active_pane = beside.clone();
        let (direction, side) = edge.split();
        self.add_split(direction, side, window, cx);
        let to = self.active_pane.clone();
        self.move_tab(from, tab, &to, None, window, cx);
    }

    /// Moves a tab into another pane, or before the tab that is at `place` of either.
    pub fn move_tab(
        &mut self,
        from: &PaneId,
        tab: &TabId,
        to: &PaneId,
        place: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some((from, _)), Some((to, _))) = (self.panes.get(from), self.panes.get(to)) else {
            return;
        };
        let to = to.clone();
        if from == &to {
            if let Some(place) = place {
                to.update(cx, |pane, cx| pane.reorder(tab, place, window, cx));
            }
            return;
        }
        let tab = from
            .clone()
            .update(cx, |pane, cx| pane.remove(tab, window, cx));
        if let Some(tab) = tab {
            to.update(cx, |pane, cx| pane.adopt(tab, place, window, cx));
        }
        self.drop_empty_panes(window, cx);
    }

    pub(super) fn drop_empty_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty: Vec<_> = self.layout.panes().into_iter().cloned().collect();
        for id in empty {
            if self.panes.len() > 1 && self.panes[&id].0.read(cx).is_empty() {
                self.layout.remove(&id);
                self.panes.remove(&id);
            }
        }
        if !self.panes.contains_key(&self.active_pane)
            && let Some(first) = self.layout.panes().first()
        {
            self.active_pane = (*first).clone();
            window.focus(&self.pane().focus_handle(cx), cx);
        }
        self.active_changed(window, cx);
    }

    pub(super) fn render_layout(&self, tree: &PaneTree, cx: &App) -> AnyElement {
        match tree {
            PaneTree::Leaf { id } => {
                let pane = self.panes.get(id).map(|(pane, _)| pane.clone());
                div().size_full().children(pane).into_any_element()
            }
            PaneTree::Split {
                id,
                direction,
                children,
                sizes,
            } => {
                let is_row = *direction == SplitDirection::Horizontal;
                let last = children.len().saturating_sub(1);
                let beside_tabs = if has_plain_page(cx) {
                    TOP_BAR_HEIGHT
                } else {
                    Pixels::ZERO
                };
                let cells = children.iter().zip(sizes).enumerate();
                let cells = cells.map(|(index, (child, size))| {
                    let cell = div()
                        .relative()
                        .flex_none()
                        .map(|cell| {
                            if is_row {
                                cell.h_full().w(relative(size / 100.))
                            } else {
                                cell.w_full().h(relative(size / 100.))
                            }
                        })
                        .child(self.render_layout(child, cx));
                    if index == last {
                        return cell;
                    }
                    let dragged = PaneBorder {
                        split: id.clone(),
                        index,
                    };
                    let line = div().absolute();
                    let line = if is_row {
                        line.top(beside_tabs)
                            .bottom_0()
                            .right_0()
                            .child(Separator::vertical())
                    } else {
                        line.bottom_0()
                            .left_0()
                            .w_full()
                            .child(Separator::horizontal())
                    };
                    cell.child(line)
                        .child(border(("pane-border", index), *direction, dragged))
                });
                div()
                    .id(gpui::ElementId::Name(id.to_string().into()))
                    .size_full()
                    .flex()
                    .when(!is_row, |split| split.flex_col())
                    .children(cells)
                    .into_any_element()
            }
        }
    }

    pub(super) fn drag_pane_border(
        &mut self,
        event: &DragMoveEvent<PaneBorder>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dragged = event.drag(cx).clone();
        let Some((area, direction, end)) = area_of(&self.layout, &dragged, self.bounds) else {
            return;
        };
        let (position, length) = match direction {
            SplitDirection::Horizontal => (event.event.position.x - end, area.size.width),
            SplitDirection::Vertical => (event.event.position.y - end, area.size.height),
        };
        if length > Pixels::ZERO {
            self.layout
                .resize(&dragged.split, dragged.index, position / length * 100.);
            self.session_changed(cx);
            cx.notify();
        }
    }
}

/// Where a split is in the window, its direction, and where the child before a border ends.
fn area_of(
    tree: &PaneTree,
    border: &PaneBorder,
    area: Bounds<Pixels>,
) -> Option<(Bounds<Pixels>, SplitDirection, Pixels)> {
    let PaneTree::Split {
        id,
        direction,
        children,
        sizes,
    } = tree
    else {
        return None;
    };
    let mut rest = area;
    for (index, (child, size)) in children.iter().zip(sizes).enumerate() {
        let mut cell = rest;
        let end = match direction {
            SplitDirection::Horizontal => {
                cell.size.width = area.size.width * (size / 100.);
                rest.origin.x = cell.right();
                cell.right()
            }
            SplitDirection::Vertical => {
                cell.size.height = area.size.height * (size / 100.);
                rest.origin.y = cell.bottom();
                cell.bottom()
            }
        };
        if *id == border.split {
            if index == border.index {
                return Some((area, *direction, end));
            }
        } else if let Some(found) = area_of(child, border, cell) {
            return Some(found);
        }
    }
    None
}

#[derive(Clone)]
pub(super) struct PaneBorder {
    split: Arc<str>,
    index: usize,
}

/// Shows nothing, because a border moves itself while it is dragged.
pub(super) struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The edge between two areas, which the user can drag.
pub(super) fn border<D: 'static>(
    id: impl Into<gpui::ElementId>,
    direction: SplitDirection,
    dragged: D,
) -> impl IntoElement {
    let edge = div().id(id.into()).absolute().occlude();
    let edge = match direction {
        SplitDirection::Horizontal => edge
            .top_0()
            .bottom_0()
            .right(px(-3.))
            .w(rems_from_px(6.))
            .cursor(CursorStyle::ResizeLeftRight),
        SplitDirection::Vertical => edge
            .left_0()
            .right_0()
            .bottom(px(-3.))
            .h(rems_from_px(6.))
            .cursor(CursorStyle::ResizeUpDown),
    };
    edge.on_drag(dragged, |_, _, _, cx| cx.new(|_| NoPreview))
}
