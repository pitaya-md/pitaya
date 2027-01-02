use std::{rc::Rc, sync::Arc, time::Duration};

use drawing::Drawing;
use editor::{Editor, Selection};
use gpui::{
    App, AppContext, Context, DevicePixels, Div, Entity, Focusable, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, ParsedSvg, Pixels, Render, RenderImage, Role,
    SharedString, Size, Stateful, StatefulInteractiveElement, Styled, StyledImage, SvgRenderer,
    SvgSize, SvgTextFont, Task, WeakEntity, Window, div, img, prelude::FluentBuilder, px, relative,
    size,
};
use language::{Language, Text, tr};
use large_stack::with_large_stack;
use markdown_ui::{LinkTarget, OpenLink};
use mermaid::{Canceller, Look, Svg};
use ui::{
    ActiveTheme, Button, ButtonVariant, ControlSize, Icon, IconName, Label, Spinner, ThemeContext,
    Tone, Tooltip,
};
use workspace::{Document, Workspace};

use crate::{
    board::{Copy, open_board, show_board},
    look::look,
    source::{Content, Kind},
    tab::open_diagram,
    viewer::show_diagram,
    words::in_one_line,
};

const MAX_HEIGHT: Pixels = px(480.);
const DRAWING: Text = tr!("Drawing");
pub(crate) const DIAGRAM: Text = tr!("Mermaid Diagram");
const UNREADABLE: Text = tr!("This picture cannot be read");
pub(crate) const EMPTY: Text = tr!("There is nothing in it yet");
const PADDING: Pixels = px(12.);
const MESSAGE_HEIGHT: Pixels = px(80.);
/// How long the source has to stay the same before the picture follows it.
const PAUSE: Duration = Duration::from_millis(250);

/// The note that a picture is from.
pub(crate) struct Home {
    pub document: Entity<Document>,
    pub workspace: WeakEntity<Workspace>,
}

/// One picture in a note, with its name below.
pub struct DiagramView {
    content: Content,
    state: State,
    /// What a Mermaid diagram got its colors and its font from.
    theme: Option<Rc<ActiveTheme>>,
    /// Reads the content. `None` until the view shows for the first time, and when it is done.
    reading: Option<Reading>,
    picture: Option<Picture>,
    /// A screen reader asked for the words. It gets them also where the view does not show.
    is_heard: bool,
    /// Finds what a diagram says, which nobody else needs.
    listening: Option<Task<()>>,
    /// The size that is being painted.
    painting: Option<(Size<DevicePixels>, Task<()>)>,
    width: Pixels,
    /// Where the block is in the text, when that can be edited.
    source: Option<(Entity<Editor>, usize)>,
    home: Home,
    /// Which one of the blocks with the same drawing it is, or of the Mermaid diagrams.
    nth: usize,
}

#[derive(Clone)]
pub enum State {
    Waiting,
    Ready(Parsed),
    Empty(SharedString),
    /// Nothing can show, for this reason.
    Broken(SharedString),
}

/// A picture that can be painted in any size.
#[derive(Clone)]
pub struct Parsed {
    title: SharedString,
    /// What a screen reader says, once it is known.
    words: Option<SharedString>,
    svg: Arc<ParsedSvg>,
    size: Size<Pixels>,
    /// Where its links lead, and the area of each in parts of the picture.
    links: Arc<[(String, [f32; 4])]>,
    /// What it came from, when that was Mermaid.
    diagram: Option<Arc<Svg>>,
}

/// Work on a picture, which ends when nobody waits for it any more.
struct Reading {
    _task: Task<()>,
    canceller: Canceller,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.canceller.cancel();
    }
}

struct Picture {
    size: Size<DevicePixels>,
    image: Arc<RenderImage>,
}

impl Parsed {
    pub(crate) fn diagram(&self) -> Option<&Arc<Svg>> {
        self.diagram.as_ref()
    }
}

impl State {
    fn read(
        content: &Content,
        look: Option<&Look>,
        canceller: &Canceller,
        renderer: &SvgRenderer,
    ) -> Self {
        match (content.kind, look) {
            (Kind::Mermaid, Some(look)) => Self::mermaid(&content.text, look, canceller, renderer),
            _ => Self::drawing(&content.text, renderer),
        }
    }

    fn mermaid(text: &str, look: &Look, canceller: &Canceller, renderer: &SvgRenderer) -> Self {
        let title = SharedString::from(DIAGRAM);
        let fonts = renderer.clone();
        let drawn = mermaid::render(text, look, canceller, move |text, font| {
            let font = SvgTextFont {
                family: font.family,
                size: font.size as f32,
                weight: font.weight,
                style: "normal",
            };
            let width = fonts.measure_text_width(text, &font).ok()?;
            Some(f64::from(width))
        });
        match drawn {
            Ok(Some(svg)) => {
                let size = [svg.width, svg.height];
                match Self::parse(title, &svg.markup, size, renderer) {
                    Self::Ready(parsed) => Self::Ready(Parsed {
                        links: svg
                            .links
                            .iter()
                            .map(|it| (it.address.clone(), it.area))
                            .collect(),
                        diagram: Some(Arc::new(svg)),
                        ..parsed
                    }),
                    broken => broken,
                }
            }
            Ok(None) => Self::Empty(title),
            Err(error) => Self::Broken(error.to_string().into()),
        }
    }

    fn drawing(text: &str, renderer: &SvgRenderer) -> Self {
        let drawing = match Drawing::parse(text) {
            Ok(drawing) => drawing,
            Err(error) => {
                log::warn!("a drawing cannot show: {error}");
                return Self::Broken(UNREADABLE.into());
            }
        };
        let title = SharedString::from(drawing.title.clone());
        let Some(svg) = drawing.to_svg() else {
            return Self::Empty(title);
        };
        match Self::parse(title, &svg.markup, [svg.width, svg.height], renderer) {
            Self::Ready(parsed) => Self::Ready(Parsed {
                words: Some(drawing_words(&drawing).into()),
                links: svg
                    .links
                    .into_iter()
                    .map(|it| (it.address, it.area))
                    .collect(),
                ..parsed
            }),
            broken => broken,
        }
    }

    fn parse(
        title: SharedString,
        markup: &str,
        [width, height]: [f64; 2],
        renderer: &SvgRenderer,
    ) -> Self {
        match renderer.parse_svg(markup.as_bytes()) {
            Ok(parsed) => Self::Ready(Parsed {
                words: None,
                title,
                svg: Arc::new(parsed),
                size: size(px(width as f32), px(height as f32)),
                links: Arc::default(),
                diagram: None,
            }),
            Err(error) => {
                log::error!("a picture became SVG that cannot be read: {error}");
                Self::Broken(UNREADABLE.into())
            }
        }
    }
}

fn diagram_words(svg: &Svg) -> Option<String> {
    let told = svg.read();
    let told = told.inspect_err(|error| log::warn!("a diagram has no words: {error}"));
    let told = told.ok()?;
    let words = told.words.into_iter().map(|it| (it.text, it.area));
    let about = told.description.as_deref();
    Some(in_one_line(DIAGRAM.as_str(), about, words.collect()))
}

fn drawing_words(drawing: &Drawing) -> String {
    let words = drawing.words().map(|(text, area)| (text.to_owned(), area));
    in_one_line(&spoken_name(&drawing.title), None, words.collect())
}

fn spoken_name(title: &str) -> String {
    match title == DIAGRAM.as_str() {
        true => title.to_owned(),
        false => spoken_title(title),
    }
}

/// The title of a drawing alone would not say that there is one. A drawing without a title has the
/// word for it in the language in which it was made.
pub(crate) fn spoken_title(title: &str) -> String {
    let mut words = Language::ALL.into_iter().map(|it| DRAWING.in_language(it));
    match title.is_empty() || words.any(|word| word == title) {
        true => DRAWING.to_string(),
        false => tr!("Drawing {title}"),
    }
}

impl DiagramView {
    pub(crate) fn new(content: Content, home: Home, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| this.drop_picture(cx)).detach();
        Self {
            content,
            state: State::Waiting,
            theme: None,
            reading: None,
            picture: None,
            is_heard: false,
            listening: None,
            painting: None,
            width: Pixels::ZERO,
            source: None,
            home,
            nth: 0,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The size of the picture that shows, in pixels of the screen.
    pub fn painted(&self) -> Option<Size<DevicePixels>> {
        self.picture.as_ref().map(|picture| picture.size)
    }

    /// The picture that shows.
    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.picture.as_ref().map(|picture| picture.image.clone())
    }

    pub(crate) fn place(&mut self, width: Pixels, source: Option<(Entity<Editor>, usize)>) {
        self.width = width;
        self.source = source;
    }

    /// The picture before stays until the new one is ready.
    pub(crate) fn set_content(&mut self, content: Content, cx: &mut Context<Self>) {
        self.content = content;
        if self.reading.is_some() || !matches!(self.state, State::Waiting) {
            self.read(PAUSE, cx);
        }
        cx.notify();
    }

    /// What a screen reader says in place of the source. Its name, until the picture is read.
    pub(crate) fn read_aloud(&mut self, cx: &mut Context<Self>) -> String {
        self.is_heard = true;
        self.keep_up(cx);
        self.listen(cx);
        let name = spoken_name(&self.name());
        match &self.state {
            State::Ready(parsed) => parsed.words.as_ref().map_or(name, |it| it.to_string()),
            State::Empty(_) => format!("{name}: {EMPTY}"),
            State::Broken(reason) => format!("{name}: {reason}"),
            State::Waiting => name,
        }
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        let State::Ready(Parsed {
            words: None,
            diagram: Some(svg),
            ..
        }) = &self.state
        else {
            return;
        };
        if self.listening.is_some() {
            return;
        }
        let svg = svg.clone();
        let words = cx.background_spawn(async move {
            with_large_stack("diagram", || diagram_words(&svg)).flatten()
        });
        self.listening = Some(cx.spawn(async move |this, cx| {
            let words = words.await;
            this.update(cx, |this, cx| {
                if let State::Ready(parsed) = &mut this.state {
                    parsed.words = words.map(SharedString::from);
                    cx.refresh_windows();
                }
            })
            .ok();
        }));
    }

    fn name(&self) -> SharedString {
        match &self.state {
            State::Ready(parsed) => parsed.title.clone(),
            State::Empty(title) => title.clone(),
            State::Waiting | State::Broken(_) => match self.content.kind {
                Kind::Drawing => DRAWING.into(),
                Kind::Mermaid => DIAGRAM.into(),
            },
        }
    }

    /// Reads what was never read, and draws again in a new theme.
    pub(crate) fn keep_up(&mut self, cx: &mut Context<Self>) {
        let is_unread = matches!(self.state, State::Waiting) && self.reading.is_none();
        let theme = self.theme.as_ref();
        if is_unread || theme.is_some_and(|theme| !Rc::ptr_eq(theme, cx.theme())) {
            self.read(Duration::ZERO, cx);
        }
    }

    fn read(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let content = self.content.clone();
        let renderer = cx.svg_renderer();
        let theme = cx.theme().clone();
        let look = (content.kind == Kind::Mermaid).then(|| look(&theme));
        self.theme = look.is_some().then_some(theme);
        let canceller = Canceller::default();
        let handle = canceller.clone();
        let task = cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let read = cx.background_spawn(async move {
                with_large_stack("diagram", || {
                    State::read(&content, look.as_ref(), &handle, &renderer)
                })
                .unwrap_or_else(|| State::Broken(UNREADABLE.into()))
            });
            let state = read.await;
            this.update(cx, |this, cx| {
                this.reading = None;
                this.listening = None;
                this.painting = None;
                match &state {
                    State::Ready(_) => {
                        if let Some(picture) = &mut this.picture {
                            picture.size = Size::default();
                        }
                    }
                    _ => this.drop_picture(cx),
                }
                this.state = state;
                cx.notify();
                if this.is_heard {
                    cx.refresh_windows();
                }
            })
            .ok();
        });
        self.reading = Some(Reading {
            _task: task,
            canceller,
        });
    }

    /// Paints the picture in the size that it has on the screen, unless it is there already.
    fn paint(&mut self, parsed: &Parsed, size: Size<DevicePixels>, cx: &mut Context<Self>) {
        let is_painted = self.painted() == Some(size);
        let is_coming = self
            .painting
            .as_ref()
            .is_some_and(|(coming, _)| *coming == size);
        if is_painted || is_coming {
            return;
        }
        let renderer = cx.svg_renderer();
        let svg = parsed.svg.clone();
        let painted = cx.background_spawn(async move {
            with_large_stack("diagram", || {
                renderer.render_parsed(&svg, SvgSize::Size(size))
            })
        });
        let task = cx.spawn(async move |this, cx| {
            let painted = painted.await;
            this.update(cx, |this, cx| {
                this.painting = None;
                match painted {
                    Some(Ok(image)) => {
                        this.drop_picture(cx);
                        this.picture = Some(Picture { size, image });
                    }
                    failed => {
                        if let Some(Err(error)) = failed {
                            log::error!("a picture cannot be painted: {error}");
                        }
                        this.drop_picture(cx);
                        this.state = State::Broken(UNREADABLE.into());
                    }
                }
                cx.notify();
            })
            .ok();
        });
        self.painting = Some((size, task));
    }

    fn drop_picture(&mut self, cx: &mut App) {
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture.image, None);
        }
    }

    pub(crate) fn set_nth(&mut self, nth: usize) {
        self.nth = nth;
    }

    pub fn open_board(&mut self, in_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = drawing::id_of(&self.content.text) else {
            return;
        };
        let copy = Copy { id, nth: self.nth };
        let document = self.home.document.clone();
        let workspace = self.home.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    if in_tab {
                        let path = document.read(cx).path().clone();
                        open_board(workspace, path, &copy, window, cx);
                    } else {
                        show_board(workspace, document, &copy, window, cx);
                    }
                })
                .ok();
        });
    }

    /// Shows a Mermaid diagram in a window over the note.
    pub fn enlarge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (view, workspace) = (cx.entity(), self.home.workspace.clone());
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    show_diagram(workspace, view, window, cx);
                })
                .ok();
        });
    }

    /// Shows a Mermaid diagram in a tab.
    pub fn open_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.home.document.read(cx).path().clone();
        let (nth, workspace) = (self.nth, self.home.workspace.clone());
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    open_diagram(workspace, path, nth, window, cx);
                })
                .ok();
        });
    }

    /// Follows a link of a diagram as if it were in the text of the note.
    pub(crate) fn follow(&self, address: String, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.home.document.clone();
        let workspace = self.home.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    let link = OpenLink {
                        target: LinkTarget::Destination(address),
                        in_new_tab: true,
                    };
                    workspace.open_link_of(&document, link, window, cx);
                })
                .ok();
        });
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self.name();
        let has_board = self.content.kind == Kind::Drawing
            && matches!(self.state, State::Ready(_) | State::Empty(_));
        let board = has_board.then(|| {
            Button::new("diagram-edit", tr!("Edit"))
                .size(ControlSize::Mini)
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(|this, _, window, cx| this.open_board(false, window, cx)))
        });
        let is_diagram = matches!(&self.state, State::Ready(parsed) if parsed.diagram.is_some());
        let enlarge = is_diagram.then(|| {
            Button::icon_only("diagram-enlarge", IconName::Expand, tr!("Enlarge"))
                .size(ControlSize::Mini)
                .on_click(cx.listener(|this, _, window, cx| this.enlarge(window, cx)))
        });
        let is_in_vault = self.home.document.read(cx).outside().is_none();
        let tab = (is_in_vault && (has_board || is_diagram)).then(|| {
            let label = if is_diagram {
                tr!("Open in Tab")
            } else {
                tr!("Edit in Tab")
            };
            Button::icon_only("diagram-tab", IconName::ExternalLink, label)
                .size(ControlSize::Mini)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if is_diagram {
                        this.open_tab(window, cx);
                    } else {
                        this.open_board(true, window, cx);
                    }
                }))
        });
        let source = self.source.clone().map(|(editor, start)| {
            Button::icon_only("diagram-source", IconName::Code, tr!("Show Source"))
                .size(ControlSize::Mini)
                .on_click(move |_, window, cx| {
                    editor.focus_handle(cx).focus(window, cx);
                    editor.update(cx, |editor, cx| {
                        editor.set_selections(Selection::caret(start), cx);
                    });
                })
        });
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(PADDING)
            .py(px(6.))
            .child(Icon::new(match self.content.kind {
                Kind::Drawing => IconName::PencilLine,
                Kind::Mermaid => IconName::Image,
            }))
            .child(div().flex_1().min_w_0().child(Label::new(name)))
            .children(board)
            .children(enlarge)
            .children(tab)
            .children(source)
    }
}

/// Lies over a link of a picture and says where it leads.
pub(crate) fn link_area(
    number: usize,
    address: &str,
    [left, top, right, bottom]: [f32; 4],
) -> Stateful<Div> {
    div()
        .id(("diagram-link", number))
        .debug_selector(move || format!("diagram-link-{number}"))
        .absolute()
        .left(relative(left))
        .top(relative(top))
        .w(relative(right - left))
        .h(relative(bottom - top))
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(address.to_owned())
        .tooltip(Tooltip::new(address.to_owned()).build())
}

/// The size on the screen: as large as it was drawn, unless there is less room.
fn fitted(drawn: Size<Pixels>, width: Pixels) -> Size<Pixels> {
    let scale = (width / drawn.width).min(MAX_HEIGHT / drawn.height).min(1.);
    size(drawn.width * scale, drawn.height * scale)
}

impl Render for DiagramView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_up(cx);
        let room = (self.width - PADDING * 2.).max(px(1.));
        let message = |text: SharedString| {
            let label = Label::new(text).tone(Tone::Muted);
            div()
                .min_h(MESSAGE_HEIGHT)
                .flex()
                .items_center()
                .child(label)
        };
        let body = match self.state.clone() {
            State::Waiting => {
                let spinner = Spinner::new("diagram-reading", tr!("Opening Picture"));
                div().h(MESSAGE_HEIGHT).flex().items_center().child(spinner)
            }
            State::Empty(_) => message(EMPTY.into()),
            State::Broken(reason) => message(reason),
            State::Ready(parsed) => {
                let shown = fitted(parsed.size, room);
                let pixels = shown.map(|side| {
                    DevicePixels((side * window.scale_factor()).ceil().as_f32().max(1.) as i32)
                });
                self.paint(&parsed, pixels, cx);
                let picture = self.picture.as_ref().map(|picture| {
                    img(picture.image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                });
                let links = parsed.links.iter().enumerate();
                let links = links.map(|(number, (address, area))| {
                    let to = address.clone();
                    let area = link_area(number, address, *area);
                    area.on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.follow(to.clone(), window, cx);
                    }))
                });
                let links: Vec<_> = links.collect();
                let shown = div()
                    .id("diagram-picture")
                    .debug_selector(|| "diagram-picture".into())
                    .relative()
                    .w(shown.width)
                    .h(shown.height)
                    .rounded(px(4.))
                    .overflow_hidden()
                    .children(picture)
                    .children(links)
                    .when(parsed.diagram.is_some(), |shown| {
                        shown
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| this.enlarge(window, cx)))
                    });
                div().child(shown)
            }
        };
        let colors = &cx.theme().colors;
        div()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(colors.border_subtle)
            .bg(match self.content.kind {
                Kind::Drawing => colors.fill_quiet,
                Kind::Mermaid => colors.background,
            })
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pt(PADDING)
                    .px(PADDING)
                    .child(body),
            )
            .child(self.footer(cx))
    }
}
