use drawing::{ArrowKind, Figure, FillStyle, FontKind, StrokeStyle, Style, StyleChange};
use gpui::{
    App, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Rgba, SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};
use language::{Language, Text, tr};
use theme::parse_option_color;
use ui::{
    Button, ColorWell, ControlSize, IconName, Label, SegmentedControl, ThemeContext, Tone,
    ZOOM_STEP,
};

use super::{DrawingBoard, Tool, writing::measure};

const PADDING: Pixels = px(6.);
const SWATCH: Pixels = px(14.);
const SWATCH_BUTTON: Pixels = px(34.);

const TOOLS: [(Tool, IconName, Text, &str); 11] = [
    (Tool::Select, IconName::Cursor, tr!("Select"), "v"),
    (Tool::Hand, IconName::Hand, tr!("Move Canvas"), "h"),
    (
        Tool::Figure(Figure::Rectangle),
        IconName::Square,
        tr!("Rectangle"),
        "r",
    ),
    (
        Tool::Figure(Figure::Diamond),
        IconName::Diamond,
        tr!("Diamond"),
        "d",
    ),
    (
        Tool::Figure(Figure::Ellipse),
        IconName::Circle,
        tr!("Ellipse"),
        "o",
    ),
    (
        Tool::Figure(Figure::Arrow),
        IconName::ArrowUpRight,
        tr!("Arrow"),
        "a",
    ),
    (
        Tool::Figure(Figure::Line),
        IconName::Minus,
        tr!("Line"),
        "l",
    ),
    (Tool::Freehand, IconName::Pencil, tr!("Draw"), "p"),
    (Tool::Text, IconName::Text, tr!("Text"), "t"),
    (Tool::Frame, IconName::Frame, tr!("Frame"), "f"),
    (Tool::Eraser, IconName::Eraser, tr!("Eraser"), "e"),
];

/// The first colors of Excalidraw, so that drawings look the same everywhere.
const STROKES: [(Text, &str); 5] = [
    (tr!("Black"), "#1e1e1e"),
    (tr!("Red"), "#e03131"),
    (tr!("Green"), "#2f9e44"),
    (tr!("Blue"), "#1971c2"),
    (tr!("Orange"), "#f08c00"),
];
const BACKGROUNDS: [(Text, &str); 5] = [
    (tr!("No Fill"), "transparent"),
    (tr!("Red Fill"), "#ffc9c9"),
    (tr!("Green Fill"), "#b2f2bb"),
    (tr!("Blue Fill"), "#a5d8ff"),
    (tr!("Yellow Fill"), "#ffec99"),
];
const FILLS: [(Text, FillStyle); 3] = [
    (tr!("Solid"), FillStyle::Solid),
    (tr!("Lines"), FillStyle::Hachure),
    (tr!("Crossed"), FillStyle::CrossHatch),
];
const WIDTHS: [(Text, f64); 3] = [(tr!("Thin"), 1.), (tr!("Medium"), 2.), (tr!("Thick"), 4.)];
const DASHES: [(Text, StrokeStyle); 3] = [
    (tr!("Line"), StrokeStyle::Solid),
    (tr!("Dashed"), StrokeStyle::Dashed),
    (tr!("Dotted"), StrokeStyle::Dotted),
];
const ROUGHNESSES: [(Text, f64); 3] = [
    (tr!("Straight"), 0.),
    (tr!("Sketchy"), 1.),
    (tr!("Rough"), 2.),
];
const OPACITIES: [(&str, f64); 4] = [("25%", 25.), ("50%", 50.), ("75%", 75.), ("100%", 100.)];
const SIZES: [(Text, f64); 4] = [
    (tr!("S", context: "size"), 16.),
    (tr!("M", context: "size"), 20.),
    (tr!("L", context: "size"), 28.),
    (tr!("XL", context: "size"), 36.),
];

const FONTS: [(Text, FontKind); 3] = [
    (tr!("Hand-drawn"), FontKind::HandDrawn),
    (tr!("Normal"), FontKind::Normal),
    (tr!("Code"), FontKind::Code),
];

const ARROWS: [(Text, ArrowKind); 3] = [
    (tr!("Curved"), ArrowKind::Curved),
    (tr!("Sharp"), ArrowKind::Straight),
    (tr!("Right Angles"), ArrowKind::RightAngles),
];

pub(super) fn tool_for_key(key: &str) -> Option<Tool> {
    let mut tools = TOOLS.iter();
    let (tool, ..) = tools.find(|(.., shortcut)| *shortcut == key)?;
    Some(*tool)
}

pub(super) fn tool_name(tool: Tool) -> Option<Text> {
    let mut tools = TOOLS.iter();
    tools.find(|it| it.0 == tool).map(|(_, _, name, _)| *name)
}

impl DrawingBoard {
    pub(super) fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_read_only = self.is_read_only(cx);
        let tools = TOOLS.into_iter();
        let tools = tools.filter(|(tool, ..)| !is_read_only || tool.only_looks());
        let tools = tools.map(|(tool, icon, label, key)| {
            Button::icon_only(
                label.in_language(Language::English),
                icon,
                format!("{label} ({})", key.to_uppercase()),
            )
            .pressed(self.tool == tool)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(tool, cx);
                this.focus.focus(window, cx);
            }))
        });
        let tools: Vec<_> = tools.collect();
        let add_pictures =
            Button::icon_only("drawing-picture", IconName::Image, tr!("Add Pictures"))
                .on_click(cx.listener(|this, _, _, cx| this.choose_pictures(cx)));
        let view_only = Label::new(tr!("You can only view this drawing")).tone(Tone::Secondary);
        let zoom = SharedString::from(format!("{}%", (self.zoom() * 100.).round()));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(PADDING)
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .children(tools)
            .map(|bar| match is_read_only {
                true => bar.child(div().px(PADDING).child(view_only)),
                false => bar.child(add_pictures),
            })
            .child(div().flex_1())
            .child(
                Button::icon_only("drawing-undo", IconName::Undo, tr!("Undo"))
                    .disabled(self.undo.is_empty() || is_read_only)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                Button::icon_only("drawing-redo", IconName::Redo, tr!("Redo"))
                    .disabled(self.redo.is_empty() || is_read_only)
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                Button::icon_only("drawing-smaller", IconName::Minus, tr!("Zoom Out"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, None, cx))),
            )
            .child(
                Button::new("drawing-zoom", zoom)
                    .variant(ui::ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.camera = None;
                        let view = this.view;
                        this.set_view(view, cx);
                    })),
            )
            .child(
                Button::icon_only("drawing-larger", IconName::Plus, tr!("Zoom In"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
            )
    }

    /// Whether there is something whose look the user could change.
    fn shows_style(&self, cx: &App) -> bool {
        let draws = !self.tool.only_looks() && !matches!(self.tool, Tool::Frame | Tool::Eraser);
        (draws || !self.selected.is_empty()) && !self.is_read_only(cx)
    }

    /// The bars that come and go. They cover the canvas, so that it stays under the pointer.
    pub(super) fn bars_over_canvas(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .occlude()
            .bg(cx.theme().colors.background)
            .capture_any_mouse_down(cx.listener(Self::on_press_bars))
            .when(self.shows_style(cx), |bars| bars.child(self.style_bar(cx)))
            .children(self.link_bar(cx))
    }

    /// The first click on an element can bring a bar under the pointer. The second one of a double
    /// click still belongs to the canvas.
    fn on_press_bars(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count == 1 {
            self.pressed_canvas = false;
        } else if self.pressed_canvas && event.button == MouseButton::Left {
            cx.stop_propagation();
            self.on_press(event, window, cx);
        }
    }

    fn restyle(&mut self, change: &StyleChange, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        self.style.apply(change);
        if !self.selected.is_empty() {
            let measure = measure(cx.svg_renderer());
            let sheet = self.sheet.restyled(&self.selected, change, &measure);
            let sheet = sheet.arranged(&self.sheet, &measure);
            self.commit(sheet, cx);
        }
        cx.notify();
    }

    /// The look of what is selected, or else of what comes next.
    fn shown_style(&self) -> Style {
        let mut ids: Vec<_> = self.selected.iter().collect();
        ids.sort();
        let mut styles = ids.into_iter().filter_map(|id| self.sheet.style(id));
        styles.next().unwrap_or_else(|| self.style.clone())
    }

    fn are_pictures(&self) -> bool {
        let mut ids = self.selected.iter();
        !self.selected.is_empty() && ids.all(|id| self.sheet.is_picture(id))
    }

    fn style_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let style = self.shown_style();
        let is_text = |id: &&String| self.sheet.text(id).is_some();
        let texts = self.selected.iter().filter(is_text);
        let first_text = texts.clone().min().and_then(|id| self.sheet.style(id));
        let count = texts.count();
        let has_texts = count > 0 || self.tool == Tool::Text;
        let are_texts = has_texts && count == self.selected.len();
        let strokes = STROKES.map(|(label, color)| {
            let change = StyleChange::Stroke(color.into());
            swatch(label, color, style.stroke == color, change, cx)
        });
        let backgrounds = BACKGROUNDS.map(|(label, color)| {
            let change = StyleChange::Background(color.into());
            swatch(label, color, style.background == color, change, cx)
        });
        let own_stroke = own_color(
            tr!("Other Color"),
            &style.stroke,
            &STROKES,
            StyleChange::Stroke,
            cx,
        );
        let own_background = own_color(
            tr!("Other Fill"),
            &style.background,
            &BACKGROUNDS,
            StyleChange::Background,
            cx,
        );
        let opacities = OPACITIES.map(|(label, opacity)| {
            let is_same = (style.opacity - opacity).abs() < 0.5;
            (label.into(), is_same, StyleChange::Opacity(opacity))
        });
        let opacity = choice(tr!("Opacity"), opacities.into(), cx);
        let group = || div().flex().flex_none().items_center().gap(px(2.));
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .p(PADDING)
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .when(!self.are_pictures(), |bar| {
                bar.child(group().children(strokes).child(own_stroke))
            });
        let of_text = first_text.unwrap_or_else(|| style.clone());
        let bar = bar.when(has_texts, |bar| {
            let changes = SIZES.map(|(label, size)| {
                let is_same = (of_text.font_size - size).abs() < 0.5;
                (label.into(), is_same, StyleChange::FontSize(size))
            });
            let fonts = FONTS.map(|(label, font)| {
                let is_same = of_text.font == font;
                (label.into(), is_same, StyleChange::Font(font))
            });
            bar.child(choice(tr!("Font"), fonts.into(), cx))
                .child(choice(tr!("Text Size"), changes.into(), cx))
        });
        if are_texts {
            return bar.child(opacity);
        }
        if self.are_pictures() {
            let crop = self.croppable().map(|_| {
                Button::new("drawing-crop", tr!("Crop"))
                    .size(ControlSize::Small)
                    .pressed(self.cropping.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.finish_cropping(cx) {
                            this.crop_selected(cx);
                        }
                    }))
            });
            return bar.children(crop).child(opacity);
        }
        let fills =
            FILLS.map(|(label, fill)| (label.into(), style.fill == fill, StyleChange::Fill(fill)));
        let widths = WIDTHS.map(|(label, width)| {
            let is_same = (style.stroke_width - width).abs() < 0.5;
            (label.into(), is_same, StyleChange::StrokeWidth(width))
        });
        let dashes = DASHES.map(|(label, dash)| {
            let is_same = style.stroke_style == dash;
            (label.into(), is_same, StyleChange::StrokeStyle(dash))
        });
        let roughnesses = ROUGHNESSES.map(|(label, roughness)| {
            let is_same = (style.roughness - roughness).abs() < 0.5;
            (label.into(), is_same, StyleChange::Roughness(roughness))
        });
        let has_arrows = self.tool == Tool::Figure(Figure::Arrow)
            || self.selected.iter().any(|id| self.sheet.is_arrow(id));
        let arrows = ARROWS.map(|(label, kind)| {
            let is_same = style.arrow == kind;
            (label.into(), is_same, StyleChange::Arrow(kind))
        });
        bar.child(group().children(backgrounds).child(own_background))
            .when(style.background != "transparent", |bar| {
                bar.child(choice(tr!("Fill"), fills.into(), cx))
            })
            .when(has_arrows, |bar| {
                bar.child(choice(tr!("Arrow"), arrows.into(), cx))
            })
            .child(choice(tr!("Line Width"), widths.into(), cx))
            .child(choice(tr!("Line Style"), dashes.into(), cx))
            .child(choice(tr!("Roughness"), roughnesses.into(), cx))
            .child(opacity)
    }
}

fn swatch(
    label: Text,
    color: &'static str,
    is_chosen: bool,
    change: StyleChange,
    cx: &mut Context<DrawingBoard>,
) -> impl IntoElement + use<> {
    let fill = Rgba::try_from(color).ok();
    let content = div()
        .size(SWATCH)
        .rounded(px(3.))
        .border_1()
        .border_color(cx.theme().colors.border_strong)
        .when_some(fill, |swatch, fill| swatch.bg(fill));
    let button = Button::content(label.in_language(Language::English), label, content)
        .size(ControlSize::Small)
        .tooltip(ui::Tooltip::new(label))
        .pressed(is_chosen)
        .on_click(cx.listener(move |this, _, _, cx| this.restyle(&change, cx)));
    div().flex_none().w(SWATCH_BUTTON).child(button)
}

/// Shows a color that is not one of `known`, and chooses any.
fn own_color(
    label: Text,
    current: &str,
    known: &[(Text, &str)],
    change: fn(String) -> StyleChange,
    cx: &mut Context<DrawingBoard>,
) -> impl IntoElement + use<> {
    let is_known = known.iter().any(|(_, color)| *color == current);
    let color = parse_option_color(current).filter(|_| !is_known);
    let board = cx.weak_entity();
    ColorWell::new(label.in_language(Language::English), label, color)
        .size(ControlSize::Small)
        .pressed(!is_known)
        .on_change(move |color, cx| {
            let change = change(color.to_string());
            board
                .update(cx, |board, cx| board.restyle(&change, cx))
                .ok();
        })
}

fn choice(
    label: Text,
    choices: Vec<(SharedString, bool, StyleChange)>,
    cx: &mut Context<DrawingBoard>,
) -> impl IntoElement + use<> {
    let chosen = choices.iter().position(|(_, is_chosen, _)| *is_chosen);
    let labels: Vec<_> = choices.iter().map(|(label, ..)| label.clone()).collect();
    let board = cx.weak_entity();
    SegmentedControl::new(
        label.in_language(Language::English),
        label,
        labels,
        chosen.unwrap_or(usize::MAX),
    )
    .size(ControlSize::Small)
    .on_select(move |index, _, cx| {
        let Some((.., change)) = choices.get(index) else {
            return;
        };
        board.update(cx, |board, cx| board.restyle(change, cx)).ok();
    })
}
