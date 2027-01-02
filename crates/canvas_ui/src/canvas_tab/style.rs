use std::collections::HashSet;

use css::Color as AnyColor;
use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, div, prelude::FluentBuilder, px,
};
use json_canvas::{Area, Change, Color, Content, Preset};
use language::{Language, Text, tr};
use ui::{
    Button, ButtonVariant, Camera, ColorWell, ControlSize, Icon, IconName, IconSize, Popover,
    TextField, TextFieldEvent, ThemeContext, Tooltip,
};

use super::{CanvasTab, edit::new_id};
use crate::look;

const COLORS: [(Text, Option<Color>); 7] = [
    (tr!("No Color"), None),
    (tr!("Red"), Some(Color::Preset(Preset::Red))),
    (tr!("Orange"), Some(Color::Preset(Preset::Orange))),
    (tr!("Yellow"), Some(Color::Preset(Preset::Yellow))),
    (tr!("Green"), Some(Color::Preset(Preset::Green))),
    (tr!("Cyan"), Some(Color::Preset(Preset::Cyan))),
    (tr!("Purple"), Some(Color::Preset(Preset::Purple))),
];
/// How far a new group is from what it holds.
const AROUND: f64 = 20.;
const NAME_FIELD: (f32, f32) = (220., 32.);

/// The group or the arrow whose text is being written.
pub(super) struct Naming {
    pub id: String,
    /// What the field started with. A label can have lines, and the field has one.
    before: String,
    field: Entity<TextField>,
    _events: Subscription,
}

impl CanvasTab {
    pub(super) fn chosen_edge(&self) -> Option<usize> {
        let mut selected = self.selected.iter();
        let (Some(id), None) = (selected.next(), selected.next()) else {
            return None;
        };
        self.canvas.edges.iter().position(|edge| edge.id == *id)
    }

    pub(super) fn style_tools(&self, cx: &mut Context<Self>) -> [Div; 3] {
        let tab = cx.weak_entity();
        let color = Button::icon_only("canvas-color", IconName::Palette, tr!("Color"))
            .disabled(self.selected.is_empty());
        let color = Popover::new(color, move |_, cx| {
            let tab = tab.clone();
            cx.new(|cx| ColorChoice::new(tab, cx))
        });
        let group = Button::icon_only("canvas-group", IconName::Frame, tr!("Group Selection"))
            .disabled(self.selected_area().is_none())
            .on_click(cx.listener(|this, _, window, cx| this.group_selected(window, cx)));
        let has_text = match self.chosen_node() {
            Some(node) => matches!(
                self.canvas.nodes[node].content,
                Content::Text(_) | Content::Group { .. }
            ),
            None => self.chosen_edge().is_some(),
        };
        let text = Button::icon_only("canvas-text", IconName::Pencil, tr!("Edit Text"))
            .disabled(!has_text)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(node) = this.chosen_node() {
                    this.open_or_write(node, false, window, cx);
                } else if let Some(edge) = this.chosen_edge() {
                    this.name_edge(edge, window, cx);
                }
            }));
        let named = |name: &'static str, tool: AnyElement| {
            div().debug_selector(move || name.into()).child(tool)
        };
        [
            named("canvas-color", color.into_any_element()),
            named("canvas-group", group.into_any_element()),
            named("canvas-text", text.into_any_element()),
        ]
    }

    /// The color that all of them have.
    fn color_of(&self, ids: &HashSet<String>) -> Option<Option<Color>> {
        let nodes = self.canvas.nodes.iter().map(|node| (&node.id, node.color));
        let edges = self.canvas.edges.iter().map(|edge| (&edge.id, edge.color));
        let mut colors = nodes.chain(edges).filter(|(id, _)| ids.contains(*id));
        let (_, first) = colors.next()?;
        colors.all(|(_, color)| color == first).then_some(first)
    }

    /// Gives nodes and arrows a color. What the picker tells while it is open is one step of the
    /// undo.
    fn paint(
        &mut self,
        ids: &HashSet<String>,
        color: Option<Color>,
        is_picked: bool,
        cx: &mut Context<Self>,
    ) {
        let ids = ids.iter().cloned();
        let changes: Vec<_> = ids.map(|id| Change::Color { id, color }).collect();
        let version = |this: &Self, cx: &App| {
            let buffer = this.document.read(cx).buffer().read(cx);
            Some(buffer.snapshot().version())
        };
        let joins_last = is_picked && self.picked == version(self, cx);
        if self.write(&changes, joins_last, cx) {
            self.picked = version(self, cx).filter(|_| is_picked);
        }
        self.follow(cx);
    }

    /// The area of a group around the selected nodes.
    fn selected_area(&self) -> Option<Area> {
        let nodes = self.canvas.nodes.iter();
        let chosen = nodes.filter(|node| self.selected.contains(&node.id));
        let sides = chosen.map(|node| node.area.sides()).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let [left, top, right, bottom] = sides?;
        let (x, y) = ((left - AROUND).floor(), (top - AROUND).floor());
        Some(Area {
            x,
            y,
            width: (right + AROUND).ceil() - x,
            height: (bottom + AROUND).ceil() - y,
        })
    }

    fn group_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = self.selected_area().filter(|_| self.may_edit(cx)) else {
            return;
        };
        // A canvas that shows whole would move with the new group.
        self.camera = Some(self.shown_part());
        let id = new_id();
        let change = Change::AddGroup {
            id: id.clone(),
            area,
        };
        self.change(&[change], cx);
        self.selected = HashSet::from([id.clone()]);
        self.start_naming(id, None, tr!("Name of the group"), window, cx);
    }

    pub(super) fn name_group(&mut self, node: usize, window: &mut Window, cx: &mut Context<Self>) {
        let node = &self.canvas.nodes[node];
        if let Content::Group { label, .. } = &node.content {
            let (id, label) = (node.id.clone(), label.clone());
            self.start_naming(id, label, tr!("Name of the group"), window, cx);
        }
    }

    pub(super) fn name_edge(&mut self, edge: usize, window: &mut Window, cx: &mut Context<Self>) {
        let edge = &self.canvas.edges[edge];
        let (id, label) = (edge.id.clone(), edge.label.clone());
        self.start_naming(id, label, tr!("Text of the arrow"), window, cx);
    }

    fn start_naming(
        &mut self,
        id: String,
        label: Option<String>,
        says: Text,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_edit(cx) {
            return;
        }
        self.finish_writing(cx);
        self.camera = Some(self.shown_part());
        let before = label.unwrap_or_default().replace('\n', " ");
        let field = cx.new(|cx| {
            let mut field = TextField::new(says, window, cx)
                .placeholder(says)
                .size(ControlSize::Small);
            field.set_text(&before, cx);
            field.select(0..before.len(), cx);
            field
        });
        let events = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            if !this.naming.as_ref().is_some_and(|it| it.field == *field) {
                return;
            }
            match event {
                TextFieldEvent::Submitted => {
                    this.finish_naming(cx);
                    this.focus.focus(window, cx);
                }
                TextFieldEvent::Blurred => this.finish_naming(cx),
                // `step_out` hears the key too.
                TextFieldEvent::Cancelled | TextFieldEvent::Changed => {}
            }
        });
        field.focus_handle(cx).focus(window, cx);
        self.active = None;
        self.naming = Some(Naming {
            id,
            before,
            field,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn finish_naming(&mut self, cx: &mut Context<Self>) {
        let Some(Naming {
            id, before, field, ..
        }) = self.naming.take()
        else {
            return;
        };
        cx.notify();
        let label = field.read(cx).text(cx);
        if label != before {
            let label = label.trim().to_owned();
            self.change(&[Change::Label { id, label }], cx);
        }
    }

    pub(super) fn naming_field(
        &self,
        camera: Camera,
        in_view: &[usize],
        cx: &App,
    ) -> Option<AnyElement> {
        let Naming { id, field, .. } = self.naming.as_ref()?;
        let (width, height) = NAME_FIELD;
        let nodes = &self.canvas.nodes;
        let corner = if let Some(node) = nodes.iter().find(|node| node.id == *id) {
            let corner = camera.shown((node.area.x, node.area.y));
            (corner.x, corner.y - px(height))
        } else {
            let edge = self.canvas.edges.iter().find(|edge| edge.id == *id)?;
            let arrow = self.canvas.arrow(edge);
            let middle = self.label_place(&arrow, in_view);
            let middle = camera.shown(middle.unwrap_or_else(|| arrow.at(0.5)));
            (middle.x - px(width / 2.), middle.y - px(height / 2.))
        };
        // The name of a group at the edge of the view would be out of sight.
        let most = self.view.size;
        let left = corner.0.min(most.width - px(width)).max(px(0.));
        let top = corner.1.min(most.height - px(height)).max(px(0.));
        let field = div()
            .id("canvas-naming")
            .debug_selector(|| "canvas-naming".into())
            .absolute()
            .left(left)
            .top(top)
            .w(px(width))
            .rounded_full()
            .bg(cx.theme().colors.background_elevated)
            .occlude()
            .child(field.clone());
        Some(field.into_any_element())
    }
}

/// The colors for what was selected when it opened.
struct ColorChoice {
    tab: WeakEntity<CanvasTab>,
    ids: HashSet<String>,
    /// `None` when they have different ones.
    current: Option<Option<Color>>,
    focus: FocusHandle,
}

impl ColorChoice {
    fn new(tab: WeakEntity<CanvasTab>, cx: &mut Context<Self>) -> Self {
        let chosen = tab.read_with(cx, |tab, _| {
            (tab.selected.clone(), tab.color_of(&tab.selected))
        });
        let (ids, current) = chosen.unwrap_or_default();
        Self {
            tab,
            ids,
            current,
            focus: cx.focus_handle(),
        }
    }

    fn swatch(
        &self,
        (label, color): (Text, Option<Color>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let face = match look::color(color) {
            Some(color) => div()
                .size(px(18.))
                .rounded_full()
                .bg(color)
                .into_any_element(),
            None => Icon::new(IconName::Ban)
                .size(IconSize::Small)
                .into_any_element(),
        };
        let id = SharedString::from(format!(
            "canvas-color-{}",
            label.in_language(Language::English)
        ));
        let selector = id.to_string();
        let button = Button::content(id, label, face)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .tooltip(Tooltip::new(label))
            .pressed(self.current == Some(color))
            .on_click(cx.listener(move |this, _, _, cx| {
                let ids = &this.ids;
                this.tab
                    .update(cx, |tab, cx| tab.paint(ids, color, false, cx))
                    .ok();
                cx.emit(DismissEvent);
            }));
        div()
            .debug_selector(move || selector)
            .flex_none()
            .child(button)
    }
}

impl EventEmitter<DismissEvent> for ColorChoice {}

impl Focusable for ColorChoice {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ColorChoice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = match self.current {
            Some(Some(Color::Rgb([red, green, blue]))) => {
                Some(AnyColor::rgb(u32::from_be_bytes([0, red, green, blue])))
            }
            _ => None,
        };
        let (tab, ids) = (self.tab.clone(), self.ids.clone());
        let well = ColorWell::new("canvas-color-own", tr!("Another Color"), own)
            .size(ControlSize::Small)
            .pressed(own.is_some())
            .on_change(move |color, cx| {
                let [red, green, blue, _] = color.to_rgba8();
                let color = Some(Color::Rgb([red, green, blue]));
                tab.update(cx, |tab, cx| tab.paint(&ids, color, true, cx))
                    .ok();
            });
        let swatches: Vec<_> = COLORS
            .into_iter()
            .map(|color| self.swatch(color, cx).into_any_element())
            .collect();
        div()
            .track_focus(&self.focus)
            .flex()
            .items_center()
            .gap(px(2.))
            .when(!self.ids.is_empty(), |row| {
                row.children(swatches).child(well)
            })
    }
}
