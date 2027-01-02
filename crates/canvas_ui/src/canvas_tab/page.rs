use std::{collections::HashMap, sync::Arc};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, DevicePixels, Div, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, Pixels, RenderImage, Role, StatefulInteractiveElement, Styled, StyledImage,
    Window, canvas, div, img, px, size,
};
use json_canvas::{BackgroundStyle, Content, Node};
use thumbnails::{Fit, Picture, Place};
use ui::{Camera, Icon, ThemeContext};
use vault::VaultPath;
use workspace::{HoveredNote, NoteSpot};

use super::{
    CanvasTab,
    cards::{Inside, file_of, label_size, name_of, shows_text},
    paint::{Line, paint_lines},
    pointer::Hit,
};
use crate::look;

const RADIUS: f32 = 10.;
/// From which zoom arrows show their labels, and groups their names.
const LABELS_FROM: f64 = 0.15;
/// A card smaller than this on the screen shows no words.
const LEAST_WORDS: Pixels = px(28.);
/// Pictures are read at sizes that double, so that a zoom does not read them all the time.
const PICTURE_SIDES: [f32; 2] = [128., 2048.];
/// A small picture behind a group repeats no more often than this.
const MOST_TILES: usize = 400;

impl CanvasTab {
    pub(super) fn page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let camera = self.shown_part();
        let in_view = self.in_view(camera);
        let has_text = shows_text(camera.zoom);
        if has_text && self.prepare(&in_view, camera.zoom, window, cx) {
            let tab = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                tab.update(cx, |_, cx| cx.notify()).ok();
            });
        }
        self.read_pictures(&in_view, camera, window, cx);

        let is_group = |node: &&usize| {
            let content = &self.canvas.nodes[**node].content;
            matches!(content, Content::Group { .. })
        };
        let groups = in_view.iter().filter(is_group);
        let groups: Vec<_> = groups.map(|node| self.group(*node, camera, cx)).collect();
        let active = self.active.as_ref();
        let (mut cards, mut names, mut on_top) = (Vec::new(), Vec::new(), None);
        for &index in in_view.iter().filter(|node| !is_group(node)) {
            let node = &self.canvas.nodes[index];
            let is_active = active == Some(&node.id);
            let card = self.card(index, camera, is_active, cx);
            match is_active && has_text {
                true => on_top = Some(card),
                false => cards.push(card),
            }
            names.extend(self.name(index, camera, cx));
        }
        let labels = self.labels(camera, cx);
        let count = self.canvas.nodes.len();
        div()
            .id("canvas-page")
            .debug_selector(|| "canvas-page".into())
            .role(Role::Group)
            .aria_label(format!("Canvas with {count} cards"))
            .relative()
            .size_full()
            .overflow_hidden()
            .children(groups)
            .child(self.lines(camera).absolute().size_full())
            .children(cards)
            .children(names)
            .children(labels)
            .child(self.surface(cx))
            .children(on_top)
    }

    /// The nodes of which some part shows, from the lowest.
    fn in_view(&self, camera: Camera) -> Vec<usize> {
        let [left, top, right, bottom] = camera.painted(self.view);
        let nodes = self.canvas.nodes.iter().enumerate();
        let in_view = nodes.filter(|(_, node)| {
            let area = node.area;
            area.x < right && area.right() > left && area.y < bottom && area.bottom() > top
        });
        in_view.map(|(index, _)| index).collect()
    }

    /// Takes the mouse, so that the texts in the cards do not.
    fn surface(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, tab) = (cx.entity(), cx.entity());
        let listeners = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                view.update(cx, |this, cx| this.set_view(bounds, cx));
                let moved = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        let is_over = hitbox.is_hovered(window);
                        moved.update(cx, |this, cx| this.on_move(event, is_over, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        let in_new_tab = event.modifiers.secondary(cx);
                        view.update(cx, |this, cx| this.on_release(in_new_tab, window, cx));
                    }
                });
            },
        );
        let is_dragged = self.gesture.as_ref().is_some_and(|gesture| gesture.is_drag);
        let surface = div()
            .id("canvas-surface")
            .absolute()
            .inset_0()
            .occlude()
            .cursor(match self.hovered {
                _ if is_dragged => CursorStyle::ClosedHand,
                Some(Hit::Name(_)) => CursorStyle::PointingHand,
                Some(Hit::Card(_)) => CursorStyle::Arrow,
                None => CursorStyle::OpenHand,
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_menu))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .child(listeners.size_full());
        NoteSpot::several(surface, move |position, cx| {
            let (path, bounds) = tab.read(cx).file_at(position, cx)?;
            Some((HoveredNote::File { path, place: 0 }, bounds))
        })
    }

    fn set_view(&mut self, view: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        // The size is known while the window draws, when a change does not make it draw again.
        let tab = cx.weak_entity();
        cx.defer(move |cx| {
            tab.update(cx, |this, cx| {
                if let Some(id) = this.wanted.take() {
                    this.go_to(id, cx);
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn lines(&self, camera: Camera) -> gpui::Canvas<()> {
        let [left, top, right, bottom] = camera.painted(self.view);
        let lines = self.canvas.edges.iter().filter_map(|edge| {
            let arrow = self.canvas.arrow(edge);
            let [from, above, to, below] = arrow.bounds();
            let is_in_view = from < right && to > left && above < bottom && below > top;
            is_in_view.then_some(Line {
                arrow,
                color: edge.color,
                has_start: edge.from.has_arrow,
                has_end: edge.to.has_arrow,
            })
        });
        let lines: Vec<_> = lines.collect();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                paint_lines(&lines, camera, bounds, window, cx);
            },
        )
    }

    fn labels(&self, camera: Camera, cx: &App) -> Vec<Div> {
        if camera.zoom < LABELS_FROM {
            return Vec::new();
        }
        let colors = &cx.theme().colors;
        let (text_size, [left, top, right, bottom]) =
            (label_size(camera.zoom), camera.area(self.view));
        let edges = self.canvas.edges.iter().filter_map(|edge| {
            let label = edge.label.as_ref()?;
            let middle = self.canvas.arrow(edge).at(0.5);
            let is_in_view = (left..right).contains(&middle.0) && (top..bottom).contains(&middle.1);
            is_in_view.then_some((label.clone(), camera.shown(middle)))
        });
        let labels = edges.map(|(label, middle)| {
            let (width, height) = (text_size * 20., text_size * 1.8);
            div()
                .absolute()
                .left(middle.x - width / 2.)
                .top(middle.y - height / 2.)
                .w(width)
                .h(height)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w_full()
                        .px(text_size * 0.5)
                        .rounded(px(4.))
                        .bg(colors.background)
                        .text_size(text_size)
                        .text_color(colors.text_secondary)
                        .truncate()
                        .child(label.replace('\n', " ")),
                )
        });
        labels.collect()
    }

    /// An element at the place of a node, from the corner of the page.
    fn place(&self, index: usize, camera: Camera) -> (Div, Bounds<Pixels>) {
        let [left, top, right, bottom] = self.canvas.nodes[index].area.sides();
        let bounds = Bounds::from_corners(camera.shown((left, top)), camera.shown((right, bottom)));
        let place = div()
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height);
        (place, bounds)
    }

    fn group(&self, index: usize, camera: Camera, cx: &App) -> AnyElement {
        let node = &self.canvas.nodes[index];
        let colors = &cx.theme().colors;
        let color = look::color(node.color).unwrap_or(colors.text_muted);
        let (place, bounds) = self.place(index, camera);
        let radius = px(RADIUS * camera.zoom as f32).min(px(RADIUS));
        let text_size = label_size(camera.zoom);
        let name = name_of(node);
        let name = (!name.is_empty() && camera.zoom >= LABELS_FROM).then(|| {
            div()
                .absolute()
                .left_0()
                .top(-text_size * 1.7)
                .max_w(bounds.size.width)
                .text_size(text_size)
                .text_color(color)
                .truncate()
                .child(name)
        });
        place
            .rounded(radius)
            .border_1()
            .border_color(color.opacity(0.6))
            .bg(color.opacity(0.07))
            .children(self.background(node, bounds, radius, cx))
            .children(name)
            .into_any_element()
    }

    fn background(
        &self,
        node: &Node,
        bounds: Bounds<Pixels>,
        radius: Pixels,
        cx: &App,
    ) -> Option<AnyElement> {
        let (picture, fit) = picture_of(node)?;
        let image = self.image(&picture, cx)?;
        let repeats = match &node.content {
            Content::Group { background, .. } => background
                .as_ref()
                .is_some_and(|background| background.style == BackgroundStyle::Repeat),
            _ => false,
        };
        if repeats {
            return Some(tiles(image, bounds.size.width / px(node.area.width as f32)));
        }
        let fit = match fit {
            Fit::Cover => ObjectFit::Cover,
            Fit::Whole => ObjectFit::Contain,
        };
        Some(picture_in(image, fit, radius))
    }

    fn card(&self, index: usize, camera: Camera, is_active: bool, cx: &App) -> AnyElement {
        let node = &self.canvas.nodes[index];
        let colors = &cx.theme().colors;
        let (border, ground) = look::card(node.color, cx);
        let (place, bounds) = self.place(index, camera);
        let radius = px(RADIUS * camera.zoom as f32).clamp(px(2.), px(RADIUS));
        let card = place
            .overflow_hidden()
            .rounded(radius)
            .border_1()
            .border_color(if is_active { colors.accent } else { border })
            .bg(ground);
        let image = picture_of(node).and_then(|(picture, _)| self.image(&picture, cx));
        if let Some(image) = image {
            let picture = picture_in(image, ObjectFit::Contain, radius);
            return card.child(picture).into_any_element();
        }
        let (icon, text) = match shows_text(camera.zoom) {
            false => (None, name_of(node)),
            true => match self.inside(node, cx) {
                Inside::Nothing => return card.into_any_element(),
                Inside::Words(icon, text) => (icon, text),
                Inside::Text(text) => {
                    let card = card.child(text);
                    return match is_active {
                        true => card.id("canvas-active").occlude().into_any_element(),
                        false => card.into_any_element(),
                    };
                }
            },
        };
        let has_room = bounds.size.width > LEAST_WORDS && bounds.size.height > px(12.);
        let icon = icon.filter(|_| bounds.size.height > px(60.));
        let content = has_room.then(|| {
            div()
                .size_full()
                .px(px(6.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .children(icon.map(|icon| Icon::new(icon).color(colors.text_muted)))
                .child(
                    div()
                        .max_w_full()
                        .text_size(label_size(camera.zoom))
                        .text_color(colors.text_secondary)
                        .truncate()
                        .child(text),
                )
        });
        card.children(content).into_any_element()
    }

    /// The name above a card, which opens what it stands for.
    fn name(&self, index: usize, camera: Camera, cx: &App) -> Option<AnyElement> {
        let node = &self.canvas.nodes[index];
        let has_name = matches!(node.content, Content::File { .. } | Content::Link(_));
        if !has_name || !shows_text(camera.zoom) {
            return None;
        }
        let colors = &cx.theme().colors;
        let (_, bounds) = self.place(index, camera);
        let text_size = label_size(camera.zoom);
        let color = match self.hovered == Some(Hit::Name(index)) {
            true => colors.accent,
            false => colors.text_muted,
        };
        let name = div()
            .absolute()
            .left(bounds.left())
            .top(bounds.top() - text_size * 1.7)
            .w(bounds.size.width)
            .text_size(text_size)
            .text_color(color)
            .truncate()
            .child(name_of(node));
        Some(name.into_any_element())
    }

    fn read_pictures(
        &self,
        in_view: &[usize],
        camera: Camera,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scale = camera.zoom as f32 * window.scale_factor();
        let mut wanted: HashMap<VaultPath, (Picture, Place)> = HashMap::new();
        for index in in_view {
            let node = &self.canvas.nodes[*index];
            let Some((path, fit)) = picture_of(node) else {
                continue;
            };
            let vault = self.vault.read(cx);
            let stamp = vault.files().entry(&path).and_then(|entry| entry.stamp());
            let Some(stamp) = stamp else {
                continue;
            };
            let picture = Picture {
                location: vault.vault().location_of(&path),
                modified: stamp.modified,
                bytes: stamp.size,
            };
            let longest = node.area.width.max(node.area.height) as f32;
            let on_screen = (longest * scale).clamp(PICTURE_SIDES[0], PICTURE_SIDES[1]);
            let grown = on_screen.log2().ceil().exp2() / longest;
            let side = |side: f64| DevicePixels((side as f32 * grown).ceil().max(1.) as i32);
            let place = Place {
                size: size(side(node.area.width), side(node.area.height)),
                fit,
            };
            // One file can be in several cards, and is read once for the largest.
            let known = wanted.entry(path).or_insert_with(|| (picture, place));
            known.1 = Place {
                size: known.1.size.max(&place.size),
                fit: match known.1.fit == fit {
                    true => fit,
                    false => Fit::Whole,
                },
            };
        }
        let wanted: Vec<_> = wanted.into_values().collect();
        self.pictures
            .update(cx, |pictures, cx| pictures.show(wanted, cx));
    }

    fn image(&self, path: &VaultPath, cx: &App) -> Option<Arc<RenderImage>> {
        let location = self.vault.read(cx).vault().location_of(path);
        self.pictures.read(cx).image(&location).cloned()
    }
}

/// Fills the inside of the border of a card.
fn picture_in(image: Arc<RenderImage>, fit: ObjectFit, radius: Pixels) -> AnyElement {
    let picture = img(image).absolute().inset_0().size_full();
    let picture = picture
        .object_fit(fit)
        .rounded((radius - px(1.)).max(Pixels::ZERO));
    picture.into_any_element()
}

/// The picture in a card or behind a group.
fn picture_of(node: &Node) -> Option<(VaultPath, Fit)> {
    if let Content::Group { background, .. } = &node.content {
        let background = background.as_ref()?;
        let fit = match background.style {
            BackgroundStyle::Cover => Fit::Cover,
            BackgroundStyle::Ratio | BackgroundStyle::Repeat => Fit::Whole,
        };
        return Some((VaultPath::parse(&background.path).ok()?, fit));
    }
    let (path, _) = file_of(node)?;
    markdown::is_image(path.name()).then_some((path, Fit::Whole))
}

fn tiles(image: Arc<RenderImage>, zoom: f32) -> AnyElement {
    let tile = image.size(0).map(|side| px((side.0 as f32 * zoom).max(1.)));
    let painting = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let across = (bounds.size.width / tile.width).ceil() as usize;
            let down = (bounds.size.height / tile.height).ceil() as usize;
            if across.saturating_mul(down) > MOST_TILES {
                return;
            }
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for place in 0..across * down {
                    let (column, row) = ((place % across) as f32, (place / across) as f32);
                    let corner = gpui::point(tile.width * column, tile.height * row);
                    let place = Bounds::new(bounds.origin + corner, tile);
                    let corners = gpui::Corners::default();
                    let painted =
                        window.paint_image(place, place, corners, image.clone(), 0, false);
                    if let Err(error) = painted {
                        log::debug!("a background cannot be drawn: {error:#}");
                    }
                }
            });
        },
    );
    painting.size_full().into_any_element()
}
