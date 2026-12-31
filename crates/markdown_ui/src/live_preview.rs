//! Markdown that looks finished while it is written.

mod code;
mod conflict;
mod decorate;
mod folds;
mod keys;
mod preview;
mod widgets;

pub use preview::{Preview, PreviewError};
pub use widgets::{KeptSides, PreviewContext};

use crate::{
    open_link::{LinkTarget, OpenLink},
    pairs,
    style::MarkdownStyle,
    verbatim::is_verbatim,
};
use code::CodeColors;
use editor::{
    BufferEvent, ChangeSet, DecorationSet, Editor, LayerId, Selection, Snapshot, Transaction,
};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Entity, EventEmitter, Modifiers, Pixels,
    Point, Resource, Subscription, Task, WeakEntity,
};
use markdown::Document;
use std::{ops::Range, sync::Arc, time::Duration};
use theme::CalloutTypes;

/// Notes up to this size are decorated before the next frame.
const INLINE_LEN: usize = 64 * 1024;

/// How long a frame may wait for the decorations of a larger note.
const WAIT: Duration = Duration::from_millis(4);

type Updated = Result<Preview, PreviewError>;

enum State {
    /// There is no preview, because none was made yet or because the last one failed.
    Empty,
    Ready(Box<Preview>),
    Updating(Task<()>),
}

/// Keeps the decorations of an [`Editor`] in step with the Markdown it shows, and makes its keys
/// know Markdown.
pub struct LivePreview {
    editor: Entity<Editor>,
    layer: LayerId,
    colors: CodeColors,
    /// Without the types of callouts that were added.
    style: Arc<MarkdownStyle>,
    context: PreviewContext,
    state: State,
    /// Changes that the preview has not seen yet.
    pending: Vec<Arc<Transaction>>,
    /// Whether the preview was made with an older context.
    is_restyled: bool,
    /// Whether other links may lead to nothing now.
    has_other_links: bool,
    /// Whether lines can be folded.
    folds: bool,
    /// What others fold, each under a number of its own, in the order of the text.
    added_folds: Vec<(u32, Vec<Range<usize>>)>,
    shows_frontmatter: bool,
    _subscription: Subscription,
}

impl EventEmitter<OpenLink> for LivePreview {}

/// Opens the link at an offset of the note that `preview` shows. A plain click opens it here, and
/// one with the command key held in a new tab.
fn open_link(
    preview: WeakEntity<LivePreview>,
) -> impl Fn(usize, &Modifiers, &mut App) + Send + Sync {
    move |offset, modifiers, cx| {
        let in_new_tab = modifiers.secondary(cx);
        preview
            .update(cx, |preview, cx| preview.open_link(offset, in_new_tab, cx))
            .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
    }
}

impl LivePreview {
    /// `resolve_image` finds the picture that a destination in the note refers to.
    pub fn new(
        editor: Entity<Editor>,
        style: Arc<MarkdownStyle>,
        resolve_image: impl Fn(&str) -> Option<Resource> + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = editor.read(cx).buffer().clone();
        let (layer, colors) = editor.update(cx, |editor, cx| {
            editor.set_style(style.editor_style().clone(), cx);
            (editor.add_decoration_layer(0), CodeColors::new(editor))
        });
        let this = cx.weak_entity();
        let context = PreviewContext::new(style.clone(), resolve_image)
            .on_toggle_fold({
                let this = this.clone();
                move |offset, cx| {
                    this.update(cx, |this, cx| this.toggle_fold(offset, cx))
                        .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
                }
            })
            .on_open_link(open_link(this.clone()))
            .on_copy_code({
                let this = this.clone();
                move |offset, cx| {
                    this.update(cx, |this, cx| this.copy_code(offset, cx))
                        .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
                }
            })
            .on_keep_sides({
                let this = this.clone();
                move |offset, kept, cx| {
                    this.update(cx, |this, cx| this.keep_sides(offset, kept, cx))
                        .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
                }
            });
        editor.update(cx, |editor, cx| {
            keys::listen(editor, &this, cx);
            let find = {
                let this = this.clone();
                move |offset, cx: &App| {
                    let preview = this.upgrade()?;
                    preview.read(cx).current()?.clickable_link_at(offset)
                }
            };
            editor.on_link_click(find, open_link(this.clone()));
            editor.set_pairs(move |offset, cx| {
                let preview = this.upgrade();
                let is_code = preview.is_some_and(|preview| {
                    let current = preview.read(cx).current();
                    current.is_some_and(|current| is_verbatim(current.document(), offset))
                });
                if is_code {
                    pairs::PLAIN
                } else {
                    pairs::MARKDOWN
                }
            });
        });
        let mut preview = Self {
            editor,
            layer,
            colors,
            context,
            state: State::Empty,
            pending: Vec::new(),
            style,
            is_restyled: false,
            has_other_links: false,
            folds: true,
            added_folds: Vec::new(),
            shows_frontmatter: false,
            _subscription: cx.subscribe(&buffer, |this, _, BufferEvent::Edited(change), cx| {
                this.move_added_folds(change);
                this.pending.push(change.clone());
                this.advance(cx);
            }),
        };
        preview.set_folding(true, cx);
        preview.advance(cx);
        preview
    }

    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    /// The decoration layer that the preview keeps up to date.
    pub fn layer(&self) -> LayerId {
        self.layer
    }

    /// The decoration layer with the colors of code.
    pub fn code_layer(&self) -> LayerId {
        self.colors.layer
    }

    /// The parsed note. `None` while a large note is being parsed.
    pub fn document(&self) -> Option<&Document> {
        match &self.state {
            State::Ready(preview) => Some(preview.document()),
            State::Empty | State::Updating(_) => None,
        }
    }

    /// The parsed note together with its text. `None` while the preview is behind the text, because
    /// the places in the document are not those of the text then.
    pub fn current_document(&self, cx: &App) -> Option<(&Document, Snapshot)> {
        let State::Ready(preview) = &self.state else {
            return None;
        };
        let text = self.editor.read(cx).buffer().read(cx).snapshot();
        let is_current = preview.decorations().base().version() == text.version();
        is_current.then(|| (preview.document(), text))
    }

    pub fn set_style(&mut self, style: Arc<MarkdownStyle>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_style(style.editor_style().clone(), cx);
        });
        let types = self.context.style().callout_types().clone();
        self.restyle(style, types, cx);
    }

    /// Adds types of callouts, and changes those that the theme has.
    pub fn set_callout_types(&mut self, types: Arc<CalloutTypes>, cx: &mut Context<Self>) {
        if *self.context.style().callout_types() != types {
            self.restyle(self.style.clone(), types, cx);
        }
    }

    fn restyle(
        &mut self,
        style: Arc<MarkdownStyle>,
        types: Arc<CalloutTypes>,
        cx: &mut Context<Self>,
    ) {
        self.context.set_style(if types.is_empty() {
            style.clone()
        } else {
            Arc::new(style.with_callout_types(types))
        });
        self.style = style;
        self.is_restyled = true;
        self.advance(cx);
    }

    /// Tells which links lead to nothing, for them to look different. Call it again when the answer
    /// for a link may be another one. `is_missing` runs for each link that is drawn, so it must be
    /// quick.
    pub fn set_missing_links(
        &mut self,
        is_missing: impl Fn(&LinkTarget) -> bool + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) {
        self.context = self.context.clone().with_missing_links(is_missing);
        if let State::Ready(preview) = &mut self.state
            && !preview.has_other_links(&self.context)
        {
            preview.keep_links(self.context.clone());
            return;
        }
        self.has_other_links = true;
        self.advance(cx);
    }

    pub fn shows_frontmatter(&self) -> bool {
        self.shows_frontmatter
    }

    /// Shows the frontmatter as text, where the caret and the find bar reach it. Frontmatter that
    /// cannot be read always shows.
    pub fn set_shows_frontmatter(&mut self, shows_frontmatter: bool, cx: &mut Context<Self>) {
        if self.shows_frontmatter != shows_frontmatter {
            self.shows_frontmatter = shows_frontmatter;
            self.show(cx);
            cx.notify();
        }
    }

    /// The preview, unless it is behind the text.
    fn current(&self) -> Option<&Preview> {
        match &self.state {
            State::Ready(preview) if self.pending.is_empty() => Some(preview),
            _ => None,
        }
    }

    /// What the link under a point in the window leads to, and where its row shows it.
    pub fn link_under(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<(LinkTarget, Bounds<Pixels>)> {
        let (offset, bounds) = self.editor.read(cx).link_under(position, cx)?;
        let target = self.current()?.link_target_at(offset)?;
        Some((target, bounds))
    }

    fn open_link(&self, offset: usize, in_new_tab: bool, cx: &mut Context<Self>) {
        let target = self
            .current()
            .and_then(|preview| preview.link_target_at(offset));
        if let Some(target) = target {
            cx.emit(OpenLink { target, in_new_tab });
        }
    }

    fn copy_code(&self, offset: usize, cx: &mut Context<Self>) {
        let code = self.current().and_then(|preview| preview.code_at(offset));
        if let Some(code) = code {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
        }
    }

    /// Replaces the conflict at `offset` with what the person keeps of it, as one undo step.
    fn keep_sides(&self, offset: usize, kept: KeptSides, cx: &mut Context<Self>) {
        let decided = self
            .current()
            .and_then(|preview| preview.decided_conflict(offset, kept));
        let Some((range, text)) = decided else {
            return;
        };
        let result = self.editor.update(cx, |editor, cx| {
            let changes = ChangeSet::new(editor.snapshot(), [(range.clone(), text)])?;
            editor.apply(changes, Selection::caret(range.start), cx)
        });
        if let Err(error) = result {
            log::error!("cannot decide the conflict: {error}");
        }
    }

    fn toggle_fold(&mut self, offset: usize, cx: &mut Context<Self>) {
        if let State::Ready(preview) = &mut self.state {
            match preview.toggle_fold(offset) {
                Ok(()) => self.show(cx),
                Err(error) => self.fail(&error, cx),
            }
        }
    }

    /// Starts on the changes that wait, unless an update is running already.
    fn advance(&mut self, cx: &mut Context<Self>) {
        let preview = match std::mem::replace(&mut self.state, State::Empty) {
            State::Updating(task) => {
                self.state = State::Updating(task);
                return;
            }
            State::Ready(preview) if !self.is_behind() => {
                self.state = State::Ready(preview);
                return;
            }
            State::Ready(preview) => Some(preview),
            State::Empty => None,
        };
        let changes = std::mem::take(&mut self.pending);
        let is_restyled = std::mem::take(&mut self.is_restyled);
        let has_other_links = std::mem::take(&mut self.has_other_links);
        let context = self.context.clone();
        let text = self.editor.read(cx).buffer().read(cx).snapshot();
        let len = text.len();
        let update = move || -> Updated {
            let Some(mut preview) = preview else {
                return Preview::new(&text, context);
            };
            for change in &changes {
                preview.edit(change)?;
            }
            if is_restyled {
                preview.set_context(context)?;
            } else if has_other_links {
                preview.check_links(context)?;
            }
            Ok(*preview)
        };
        if len <= INLINE_LEN {
            self.finish(update(), cx);
            return;
        }
        let updated = cx.background_spawn(async move { update() });
        match cx.foreground_executor().block_with_timeout(WAIT, updated) {
            Ok(updated) => self.finish(updated, cx),
            Err(updated) => {
                self.state = State::Updating(cx.spawn(async move |this, cx| {
                    let updated = updated.await;
                    this.update(cx, |this, cx| {
                        this.finish(updated, cx);
                        if this.is_behind() {
                            this.advance(cx);
                        }
                    })
                    .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
                }));
            }
        }
    }

    fn is_behind(&self) -> bool {
        !self.pending.is_empty() || self.is_restyled || self.has_other_links
    }

    fn finish(&mut self, updated: Updated, cx: &mut Context<Self>) {
        match updated {
            Ok(mut preview) => {
                let uncolored = preview.take_uncolored();
                let text = preview.decorations().base().clone();
                self.state = State::Ready(Box::new(preview));
                self.show(cx);
                self.color(text, uncolored, cx);
                self.drop_stale_folds(cx);
            }
            Err(error) => self.fail(&error, cx),
        }
        cx.notify();
    }

    pub(crate) fn show(&self, cx: &mut Context<Self>) {
        let State::Ready(preview) = &self.state else {
            return;
        };
        let start = match self.shows_frontmatter {
            true => 0,
            false => preview.body_start(),
        };
        self.editor.update(cx, |editor, cx| {
            editor.set_decorations(self.layer, preview.decorations().clone(), cx);
            if editor.is_source() {
                editor.set_text_start(0, cx);
            } else if self.pending.is_empty() {
                editor.set_text_start(start, cx);
            }
        });
    }

    fn fail(&mut self, error: &PreviewError, cx: &mut Context<Self>) {
        log::error!("cannot preview the note: {error}");
        self.state = State::Empty;
        self.editor.update(cx, |editor, cx| {
            let none = DecorationSet::empty(editor.snapshot());
            editor.set_decorations(self.layer, none, cx);
            self.clear_colors(editor, cx);
            editor.set_text_start(0, cx);
        });
    }
}
