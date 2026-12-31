use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use editor::{Decoration, DecorationSet, LayerId, Snapshot, Widget, WidgetContext};
use formula::{Allowance, Display, Formula, FormulaError};
use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Task, Window, div, img, px,
};
use markdown_ui::LivePreview;
use workspace::ShownNote;

use crate::{
    picture::{Fitted, Look, Picture},
    source::{Content, Source, sources},
};

const BLOCK_PADDING: Pixels = px(8.);

/// The formulas of one shown text. One that cannot be drawn shows its source.
pub struct Formulas {
    preview: Entity<LivePreview>,
    layer: LayerId,
    /// What the formulas of the note look like, or nothing for one that cannot be drawn. A formula
    /// is drawn once and stays until no place in the note has it.
    drawn: HashMap<Content, Option<Entity<Picture>>>,
    /// Draws the ones that are missing. An edit meanwhile starts another batch for what it adds.
    drawing: Vec<Batch>,
    shows_any: bool,
    _subscription: Subscription,
}

struct Batch {
    contents: Arc<HashSet<Content>>,
    _task: Task<()>,
}

impl Formulas {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        Self::draw_in(note.preview, note.layer, cx)
    }

    /// Draws the formulas of a text for as long as the entity lives.
    pub fn draw_in(preview: Entity<LivePreview>, layer: LayerId, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let subscription = cx.observe(&preview, |this: &mut Self, _, cx| this.follow(cx));
            let mut this = Self {
                preview,
                layer,
                drawn: HashMap::new(),
                drawing: Vec::new(),
                shows_any: false,
                _subscription: subscription,
            };
            this.follow(cx);
            this
        })
    }

    /// The text of the formulas that the note has, and whether each can be drawn.
    pub fn drawn(&self) -> impl Iterator<Item = (&str, bool)> {
        let drawn = self.drawn.iter();
        drawn.map(|(content, picture)| (content.text.as_str(), picture.is_some()))
    }

    /// The formulas in the text as it is now. `None` while the preview is behind it.
    fn sources(&self, cx: &App) -> Option<(Snapshot, Vec<Source>)> {
        let (document, text) = self.preview.read(cx).current_document(cx)?;
        let sources = sources(document, &text);
        Some((text, sources))
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some((text, sources)) = self.sources(cx) else {
            return;
        };
        if sources.is_empty() && !self.shows_any {
            self.drawn.clear();
            self.drawing.clear();
            return;
        }
        let mut before = std::mem::take(&mut self.drawn);
        let mut missing = HashSet::new();
        for Source { content, .. } in &sources {
            if let Some((content, picture)) = before.remove_entry(content) {
                self.drawn.insert(content, picture);
            } else if !self.drawn.contains_key(content)
                && !self
                    .drawing
                    .iter()
                    .any(|batch| batch.contents.contains(content))
            {
                missing.insert(content.clone());
            }
        }
        if !missing.is_empty() {
            self.draw(missing, cx);
        }
        self.show(&text, &sources, cx);
    }

    fn draw(&mut self, missing: HashSet<Content>, cx: &mut Context<Self>) {
        let contents = Arc::new(missing);
        let drawn = cx.background_spawn({
            let contents = contents.clone();
            async move {
                let allowance = Allowance::default();
                let drawn = contents.iter().map(|content| {
                    let formula = allowance.draw(&content.text, content.display);
                    (content.clone(), formula)
                });
                drawn.collect::<Vec<_>>()
            }
        });
        let batch = contents.clone();
        let task = cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| {
                for (content, formula) in drawn {
                    let picture = this.picture(formula, cx);
                    this.drawn.insert(content, picture);
                }
                this.drawing
                    .retain(|drawing| !Arc::ptr_eq(&drawing.contents, &batch));
                this.follow(cx);
            })
            .ok();
        });
        self.drawing.push(Batch {
            contents,
            _task: task,
        });
    }

    fn picture(
        &self,
        formula: Result<Formula, FormulaError>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Picture>> {
        let formula = formula.ok()?;
        Some(cx.new(|cx| Picture::new(formula, cx)))
    }

    fn show(&mut self, text: &Snapshot, sources: &[Source], cx: &mut Context<Self>) {
        let mut decorations = Vec::new();
        let mut places = HashMap::new();
        for Source { content, range } in sources {
            let Some(Some(picture)) = self.drawn.get(content) else {
                continue;
            };
            let place = places.entry(content).or_insert(0);
            *place += 1;
            let widget = widget(*place, content, picture.clone());
            decorations.push(match content.display {
                Display::Inline => {
                    Decoration::replace(range.clone(), widget).revealed_by(range.clone())
                }
                Display::Block => Decoration::replace_lines(range.clone(), widget)
                    .revealed_by(range.clone())
                    .alone(),
            });
        }
        self.shows_any = !decorations.is_empty();
        match DecorationSet::new(text, decorations) {
            Ok(decorations) => {
                let editor = self.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the formulas of a note cannot show: {error}"),
        }
    }
}

/// `place` counts the places in the note that show this picture.
fn widget(place: usize, content: &Content, picture: Entity<Picture>) -> Widget {
    let key = SharedString::from(format!("formula-{}-{place}", picture.entity_id()));
    let display = content.display;
    let source = SharedString::from(content.text.trim().to_owned());
    Widget::new(key.clone(), move |context, window, cx| {
        let text_size = context.text_style.font_size.to_pixels(window.rem_size());
        let formula = picture.read(cx).formula();
        let fitted = Fitted::new(formula, text_size, context.available_width);
        let Some(pixels) = fitted.pixels(window.scale_factor()) else {
            return div().child(source.clone()).into_any_element();
        };
        let look = Look {
            text_size,
            color: context.text_style.color,
            pixels,
        };
        let image = picture.update(cx, |picture, cx| picture.image(look, &context.editor, cx));
        let painted = fitted.painted();
        let image = image.map(|image| {
            img(image)
                .absolute()
                .left(-fitted.bleed)
                .top(-fitted.bleed)
                .w(painted.width)
                .h(painted.height)
                .object_fit(ObjectFit::Fill)
        });
        let shown = div()
            .id(key.clone())
            .debug_selector(|| "formula".into())
            .role(Role::Image)
            .aria_label(source.clone())
            .relative()
            .w(fitted.size.width)
            .h(fitted.size.height)
            .children(image);
        match display {
            Display::Inline => on_baseline(&fitted, context, window)
                .child(shown)
                .into_any_element(),
            Display::Block => div()
                .w(context.available_width)
                .py(BLOCK_PADDING)
                .flex()
                .justify_center()
                .child(shown)
                .into_any_element(),
        }
    })
}

/// The editor puts the middle of a widget on the middle of the text. Room on one side moves the
/// formula to where its baseline is that of the text.
fn on_baseline(fitted: &Fitted, context: &WidgetContext, window: &Window) -> Div {
    let style = &context.text_style;
    let text_size = style.font_size.to_pixels(window.rem_size());
    let text_system = window.text_system();
    let font = text_system.resolve_font(&style.font());
    let ascent = text_system.ascent(font, text_size);
    let descent = text_system.descent(font, text_size).abs();
    let line_height = style.line_height_in_pixels(window.rem_size());
    let above = (ascent + (line_height - ascent - descent) / 2.).round();
    let middle = above - line_height / 2.;
    let room = middle * 2. - fitted.ascent + (fitted.size.height - fitted.ascent);
    div().pt(room.max(px(0.))).pb((-room).max(px(0.)))
}
