//! A page of a file in a note, for `![[file.pdf#page=3]]` in a line of its own.

use std::ops::Range;

use editor::{Decoration, DecorationSet, Editor, Selection, Snapshot, Widget};
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Empty, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Task, WeakEntity, Window, div, img, px,
};
use language::{Text, tr};
use pdf::PageSize;
use ui::{Button, ControlSize, Icon, IconName, Label, Spinner, ThemeContext, Tone};
use workspace::{FileLink, LinkEnd, OpenIn, OpenVaultEvent, ShownNote, Workspace, find_link};

use crate::{
    document::{PdfDocument, State, Wants},
    is_pdf,
    view::page_in,
};

const MAX_HEIGHT: Pixels = px(480.);
const PADDING: Pixels = px(12.);
/// What a page has until the file is open.
const USUAL_PAGE: PageSize = PageSize {
    width: 612.,
    height: 792.,
};

/// The files that one shown note embeds.
pub struct PdfEmbeds {
    note: ShownNote,
    embeds: Vec<Embed>,
    _subscriptions: Vec<Subscription>,
}

struct Embed {
    source: Source,
    /// The whole line.
    range: Range<usize>,
    found: Found,
}

/// A line of the note that embeds a file.
struct Line {
    source: Source,
    range: Range<usize>,
}

#[derive(Clone, PartialEq)]
struct Source {
    name: String,
    page: usize,
}

enum Found {
    Looking {
        _task: Task<()>,
    },
    /// There is no such file, and the line looks like any other embed.
    Missing,
    View(Entity<PdfEmbed>),
}

impl PdfEmbeds {
    pub(crate) fn attach(note: ShownNote, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let subscriptions = vec![
                cx.observe_in(&note.preview, window, |this: &mut Self, _, _, cx| {
                    this.follow(cx);
                }),
                cx.subscribe(&note.vault, |this, _, event, cx| {
                    if matches!(event, OpenVaultEvent::FilesChanged) {
                        let is_there = |embed: &Embed| !matches!(embed.found, Found::Missing);
                        this.embeds.retain(is_there);
                        this.follow(cx);
                    }
                }),
            ];
            let mut this = Self {
                note,
                embeds: Vec::new(),
                _subscriptions: subscriptions,
            };
            this.follow(cx);
            this
        })
    }

    /// The pages that show now, in the order of the note.
    pub fn views(&self) -> impl Iterator<Item = &Entity<PdfEmbed>> {
        self.embeds.iter().filter_map(|embed| match &embed.found {
            Found::View(view) => Some(view),
            _ => None,
        })
    }

    /// The embeds in the text as it is now. `None` while the preview is behind it.
    fn sources(&self, cx: &App) -> Option<(Snapshot, Vec<Line>)> {
        let (document, text) = self.note.preview.read(cx).current_document(cx)?;
        let sources = document.links().filter_map(|link| {
            let link = link.is_embed.then_some(link)?;
            let name = text.slice(link.resolve(link.target)).into_owned();
            let span = link.resolve(link.span);
            let line = text.line_range(text.row_at(span.start));
            if !is_pdf(name.trim()) || text.slice(line.clone()).trim() != text.slice(span) {
                return None;
            }
            let subpath = link.subpath.map(|subpath| match subpath {
                markdown::Subpath::Heading(span) | markdown::Subpath::Block(span) => {
                    text.slice(link.resolve(span))
                }
            });
            let page = subpath.and_then(|subpath| page_in(&subpath));
            let page = page.unwrap_or_default();
            Some(Line {
                source: Source { name, page },
                range: line,
            })
        });
        let sources = sources.collect();
        Some((text, sources))
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some((text, sources)) = self.sources(cx) else {
            return;
        };
        if sources.is_empty() && self.embeds.is_empty() {
            return;
        }
        let mut old = std::mem::take(&mut self.embeds);
        for Line { source, range } in sources {
            let same = old.iter().position(|old| old.source == source);
            let found = match same {
                Some(same) => old.swap_remove(same).found,
                None => Found::Looking {
                    _task: self.look(source.clone(), cx),
                },
            };
            self.embeds.push(Embed {
                source,
                range,
                found,
            });
        }
        self.show(&text, cx);
    }

    fn look(&self, source: Source, cx: &mut Context<Self>) -> Task<()> {
        let from = self.note.document.read(cx).path().clone();
        let link = FileLink::Name(source.name.clone());
        let found = find_link(link, from, &self.note.vault, cx);
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                let view = match found {
                    LinkEnd::File(path) if is_pdf(path.as_str()) => {
                        let document = PdfDocument::of(&this.note.vault, &path, cx);
                        let (page, workspace) = (source.page, this.note.workspace.clone());
                        Some(cx.new(|cx| PdfEmbed::new(document, page, workspace, cx)))
                    }
                    _ => None,
                };
                let mut waiting = this.embeds.iter_mut();
                let embed = waiting.find(|embed| {
                    embed.source == source && matches!(embed.found, Found::Looking { .. })
                });
                if let Some(embed) = embed {
                    embed.found = view.map_or(Found::Missing, Found::View);
                }
                this.follow(cx);
            })
            .ok();
        })
    }

    fn show(&self, text: &Snapshot, cx: &mut Context<Self>) {
        let decorations = self.embeds.iter().filter_map(|embed| {
            let Found::View(view) = &embed.found else {
                return None;
            };
            let range = embed.range.clone();
            Some(
                Decoration::replace_lines(range.clone(), widget(view))
                    .revealed_by(range)
                    .alone(),
            )
        });
        match DecorationSet::new(text, decorations) {
            Ok(decorations) => {
                let editor = self.note.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.note.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the PDF files of a note cannot show: {error}"),
        }
        cx.notify();
    }
}

/// The view holds the editor that shows the widget, so the widget holds the view weakly.
fn widget(view: &Entity<PdfEmbed>) -> Widget {
    let view = view.downgrade();
    Widget::new(
        ("pdf", view.entity_id()),
        move |context, _, cx| -> AnyElement {
            let Some(view) = view.upgrade() else {
                return Empty.into_any_element();
            };
            let source =
                (!context.is_reading).then(|| (context.editor.clone(), context.range.start));
            view.update(cx, |view, _| {
                view.width = context.available_width;
                view.source = source;
            });
            div()
                .id(("pdf", view.entity_id()))
                .w(context.available_width)
                .block_mouse_except_scroll()
                .child(view)
                .into_any_element()
        },
    )
    .estimated_size(gpui::size(px(320.), MAX_HEIGHT + px(60.)))
}

/// One page of a file, with buttons that go to the others.
pub struct PdfEmbed {
    document: Entity<PdfDocument>,
    page: usize,
    workspace: WeakEntity<Workspace>,
    width: Pixels,
    /// Where the line is in the text, when that can be edited.
    source: Option<(Entity<Editor>, usize)>,
    _subscriptions: [Subscription; 2],
}

impl PdfEmbed {
    fn new(
        document: Entity<PdfDocument>,
        page: usize,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = cx.entity_id();
        let subscriptions = [
            cx.observe(&document, |_, _, cx| cx.notify()),
            cx.on_release(move |this: &mut Self, cx| {
                this.document.update(cx, |document, _| document.leave(view));
            }),
        ];
        Self {
            document,
            page,
            workspace,
            width: Pixels::ZERO,
            source: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn document(&self) -> &Entity<PdfDocument> {
        &self.document
    }

    fn step(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    fn open(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.document.read(cx).path().clone();
        let subpath = format!("page={}", self.page + 1);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.open_subpath(path, subpath, OpenIn::NewTab, window, cx);
                })
                .ok();
        });
    }

    fn footer(&self, count: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let page = self.page;
        let name = self.document.read(cx).path().name().to_owned();
        let button = |id: &'static str, icon, label: Text| {
            Button::icon_only(id, icon, label).size(ControlSize::Mini)
        };
        let edit = self.source.clone().map(|(editor, start)| {
            button("pdf-edit", IconName::Pencil, tr!("Edit Link")).on_click(move |_, window, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.update(cx, |editor, cx| {
                    editor.set_selections(Selection::caret(start), cx);
                });
            })
        });
        let pages = (count > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    button(
                        "pdf-embed-previous",
                        IconName::ChevronLeft,
                        tr!("Previous Page"),
                    )
                    .disabled(page == 0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step(page.saturating_sub(1), cx);
                    })),
                )
                .child(Label::new(tr!("{number} of {count}", number = page + 1)).tone(Tone::Muted))
                .child(
                    button("pdf-embed-next", IconName::ChevronRight, tr!("Next Page"))
                        .disabled(page + 1 >= count)
                        .on_click(cx.listener(move |this, _, _, cx| this.step(page + 1, cx))),
                )
        });
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(PADDING)
            .py(px(6.))
            .child(Icon::new(IconName::FileText))
            .child(div().flex_1().min_w_0().child(Label::new(name)))
            .children(pages)
            .children(edit)
            .child(
                button("pdf-embed-open", IconName::ExternalLink, tr!("Open in Tab"))
                    .on_click(cx.listener(Self::open)),
            )
    }
}

impl Render for PdfEmbed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        let pages = document.pages();
        if let Some(last) = pages.len().checked_sub(1) {
            self.page = self.page.min(last);
        }
        let size = pages.get(self.page).copied().unwrap_or(USUAL_PAGE);
        let available = f32::from(self.width - PADDING * 2.).max(1.);
        let scale = (available / size.width).min(f32::from(MAX_HEIGHT) / size.height);
        let pixels = size.pixels(scale * window.scale_factor());
        let picture = document.picture(self.page, pixels).cloned();
        let message = match document.state() {
            State::Open(_) if document.is_broken(self.page) => {
                Some(tr!("This page cannot be shown"))
            }
            State::NeedsPassword { .. } => Some(tr!("This PDF needs a password")),
            State::Failed(_) => Some(tr!("This PDF cannot be shown")),
            _ => None,
        };
        let mut wants = Wants::default();
        if !pages.is_empty() {
            wants.pictures.push((self.page, pixels));
        }
        let view = cx.entity_id();
        self.document
            .update(cx, |document, cx| document.want(view, wants, cx));
        let colors = &cx.theme().colors;
        let sheet = div()
            .id("pdf-embed-page")
            .debug_selector(|| "pdf-embed-page".into())
            .w(px(size.width * scale))
            .h(px(size.height * scale))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(Self::open));
        let sheet = match (message, picture) {
            (Some(message), _) => sheet
                .h(px(80.))
                .child(Label::new(message).tone(Tone::Muted)),
            (None, Some(picture)) => sheet
                .bg(gpui::white())
                .shadow_sm()
                .child(img(picture).size_full().object_fit(gpui::ObjectFit::Fill)),
            (None, None) => sheet
                .bg(gpui::white())
                .child(Spinner::new("pdf-embed-opening", tr!("Opening PDF"))),
        };
        div()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(colors.border_subtle)
            .bg(colors.fill_quiet)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pt(PADDING)
                    .px(PADDING)
                    .child(sheet),
            )
            .child(self.footer(pages.len(), cx))
    }
}
