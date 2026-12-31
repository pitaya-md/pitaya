use std::collections::HashSet;

use drawing::{Font, Sheet, Style, TextAt};
use editor::{
    Buffer, BufferEvent, Editor, EditorEvent, EditorStyle, actions::KeepPrimarySelection,
};
use gpui::{
    AppContext, Context, Edges, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    Rgba, SharedString, Styled, Subscription, SvgRenderer, SvgTextFont, TextStyle, Window, div,
    prelude::FluentBuilder, px,
};
use ui::ThemeContext;
use uuid::Uuid;

use super::{DrawingBoard, Tool};

/// Room for the caret and for letters that the editor makes wider than the picture.
const SLACK: f64 = 24.;

/// The field over a text that is being written.
pub(super) struct Writing {
    pub id: String,
    pub at: TextAt,
    /// The shape around a new text.
    container: Option<String>,
    /// Whether it stands on an arrow, which must not go through it.
    is_on_line: bool,
    /// The drawing before the first letter.
    pub before: Sheet,
    editor: Entity<Editor>,
    _subscriptions: [Subscription; 2],
}

pub(super) fn measure(renderer: SvgRenderer) -> impl Fn(&str, &Font) -> f64 {
    move |text, font| {
        let font = SvgTextFont {
            family: font.family,
            size: font.size as f32,
            weight: "normal",
            style: "normal",
        };
        let width = renderer.measure_text_width(text, &font);
        width
            .inspect_err(|error| log::error!("a text cannot be measured: {error}"))
            .map_or(0., f64::from)
    }
}

impl DrawingBoard {
    pub(super) fn write_at(
        &mut self,
        point: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_writing(cx);
        let old = self.sheet.text_at(point, 0.).map(str::to_owned);
        self.start_writing(old, None, point, window, cx);
    }

    /// Writes a text at a point, or inside of the shape that is there.
    pub(super) fn write_inside(
        &mut self,
        point: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let container = self
            .sheet
            .container_at(point, self.reach())
            .map(str::to_owned);
        match container.filter(|_| self.sheet.text_at(point, 0.).is_none()) {
            Some(container) => self.write_in(&container, window, cx),
            None => self.write_at(point, window, cx),
        }
    }

    pub(super) fn write_in(
        &mut self,
        container: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_writing(cx);
        let old = self.sheet.inner_text(container).map(str::to_owned);
        if let Some(middle) = self.sheet.middle(container) {
            self.start_writing(old, Some(container.to_owned()), middle, window, cx);
        }
    }

    fn start_writing(
        &mut self,
        old: Option<String>,
        container: Option<String>,
        point: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_read_only(cx) {
            return;
        }
        let old = old.and_then(|id| Some((id.clone(), self.sheet.text(&id)?)));
        let is_on_line = container
            .as_deref()
            .is_some_and(|id| self.sheet.is_line(id));
        let container = container.filter(|_| old.is_none());
        let (id, at) = old.unwrap_or_else(|| {
            let font = Font {
                family: self.style.font.family(),
                size: self.style.font_size,
            };
            let line_height = self.style.font.line_height();
            let at = TextAt {
                text: String::new(),
                at: (point.0, point.1 - font.size * line_height / 2.),
                width: 0.,
                font,
                line_height,
                color: self.style.stroke.clone(),
            };
            (Uuid::new_v4().to_string(), at)
        });
        let buffer = cx.new(|_| Buffer::new(&at.text));
        let style = self.text_style(&at, cx);
        let editor = cx.new(|cx| Editor::new(buffer.clone(), style, window, cx));
        editor.update(cx, |editor, cx| editor.select_all(cx));
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                this.keep_writing(cx)
            }),
            cx.subscribe(&editor, |this, editor, event, cx| {
                let is_this = |writing: &Writing| writing.editor == editor;
                if *event == EditorEvent::Blurred && this.writing.as_ref().is_some_and(is_this) {
                    this.finish_writing(cx);
                }
            }),
        ];
        editor.focus_handle(cx).focus(window, cx);
        self.selected.clear();
        self.writing = Some(Writing {
            id,
            at,
            container,
            is_on_line,
            before: self.sheet.clone(),
            editor,
            _subscriptions: subscriptions,
        });
        self.draft_version += 1;
        cx.notify();
    }

    /// Remembers where the text is that is being written, and says whether the drawing has it.
    pub(super) fn keep_text_place(&mut self) -> bool {
        let Some(writing) = &mut self.writing else {
            return false;
        };
        let now = self.sheet.text(&writing.id);
        if let Some(now) = &now {
            writing.at.at = now.at;
        }
        now.is_some()
    }

    /// Writes the text again when a change from elsewhere took it out of the drawing.
    pub(super) fn keep_text(&mut self, cx: &mut Context<Self>) {
        let writing = self.writing.as_ref();
        let is_gone = writing.is_some_and(|writing| !self.sheet.contains(&writing.id));
        if is_gone && self.problem.is_none() {
            self.keep_writing(cx);
        }
    }

    /// Puts the text into the note with each key, so that nothing is lost when the app ends.
    fn keep_writing(&mut self, cx: &mut Context<Self>) {
        let Some(writing) = &self.writing else {
            return;
        };
        let text = writing.editor.read(cx).snapshot().to_string();
        // The next letter may come soon, and a text that is deleted loses how it looks.
        if text.trim().is_empty() {
            return cx.notify();
        }
        let (id, measure) = (&writing.id, measure(cx.svg_renderer()));
        let style = Style {
            stroke: writing.at.color.clone(),
            font_size: writing.at.font.size,
            ..self.style.clone()
        };
        let container = writing.container.as_deref();
        let container = container.filter(|container| self.sheet.contains(container));
        let sheet = match container {
            Some(container) if !self.sheet.contains(id) => {
                self.sheet.with_inner_text(id, container, &text, &style)
            }
            // The shape around it can be gone. Then the text stands on its own.
            _ => {
                let at = writing.at.at;
                self.sheet.with_text(id, at, &text, &style, &measure)
            }
        };
        let sheet = sheet
            .framed(&HashSet::from([id.clone()]))
            .arranged(&self.sheet, &measure);
        self.write(&self.sheet.clone(), sheet, cx);
        cx.notify();
    }

    /// Ends the writing. All of it is one step of the undo.
    pub(super) fn finish_writing(&mut self, cx: &mut Context<Self>) {
        let Some(Writing {
            id, editor, before, ..
        }) = self.writing.take()
        else {
            return;
        };
        self.tool = Tool::Select;
        self.draft_version += 1;
        let ids = HashSet::from([id]);
        if editor.read(cx).snapshot().to_string().trim().is_empty() {
            let measure = measure(cx.svg_renderer());
            let sheet = self.sheet.deleted(&ids).arranged(&self.sheet, measure);
            self.write(&self.sheet.clone(), sheet, cx);
        }
        if !self.sheet.is_same(&before) {
            self.remember(before);
            self.selected = self.with_rest(&ids);
        }
        cx.notify();
    }

    fn text_style(&self, at: &TextAt, cx: &Context<Self>) -> EditorStyle {
        let theme = cx.theme();
        let size = at.font.size * self.zoom();
        let color = Rgba::try_from(at.color.as_str());
        let installed = |family: &&str| self.fonts.contains(*family);
        let mut families = at.font.family.split(", ");
        let family = families.find(installed).map(|it| it.to_owned().into());
        EditorStyle {
            text: TextStyle {
                color: color.map_or(gpui::black(), Into::into),
                font_family: family.unwrap_or_else(|| theme.fonts.ui.family.clone()),
                font_size: px(size as f32).into(),
                line_height: px((size * at.line_height) as f32).into(),
                ..TextStyle::default()
            },
            caret: theme.colors.caret,
            selection: theme.colors.selection,
            padding: Edges::default(),
            wraps: false,
            ..EditorStyle::default()
        }
    }

    pub(super) fn writing_field(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let writing = self.writing.as_ref()?;
        let at = &writing.at;
        let style = self.text_style(at, cx);
        if *writing.editor.read(cx).style() != style {
            writing
                .editor
                .update(cx, |editor, cx| editor.set_style(style, cx));
        }
        let zoom = self.zoom();
        let text = writing.editor.read(cx).snapshot().to_string();
        let measure = measure(cx.svg_renderer());
        let widths = text.split('\n').map(|line| measure(line, &at.font));
        let width = widths.fold(at.width, f64::max) * 1.15 * zoom + SLACK;
        let height = text.split('\n').count() as f64 * at.font.size * at.line_height * zoom;
        // A text inside of a shape moves while it grows.
        let now = self.sheet.text(&writing.id);
        let place = self.camera?.shown(now.map_or(at.at, |now| now.at));
        Some(
            div()
                .id(SharedString::from("drawing-text"))
                .absolute()
                .left(place.x)
                .top(place.y)
                .w(px(width as f32))
                .h(px(height as f32))
                .occlude()
                .when(writing.is_on_line, |field| {
                    let background = Rgba::try_from(self.sheet.background());
                    field.bg(background.map_or(gpui::white(), Into::into))
                })
                .capture_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                    cx.stop_propagation();
                    this.finish_writing(cx);
                    this.focus.focus(window, cx);
                }))
                .child(writing.editor.clone()),
        )
    }
}
