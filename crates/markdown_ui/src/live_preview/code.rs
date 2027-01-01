//! The colors of code. They are a layer of their own, which a job in the background fills, so that
//! no key waits for them.

use super::LivePreview;
use editor::{Bias, Decoration, DecorationError, DecorationSet, Editor, LayerId, Snapshot};
use gpui::{AppContext, Context, Task};
use note_text::code::{Colored, Uncolored, widened};

pub(super) struct CodeColors {
    pub layer: LayerId,
    waiting: Vec<(Snapshot, Uncolored)>,
    job: Option<Task<()>>,
}

impl CodeColors {
    pub fn new(editor: &mut Editor) -> Self {
        Self {
            layer: editor.add_decoration_layer(0),
            waiting: Vec::new(),
            job: None,
        }
    }
}

impl LivePreview {
    /// Colors what was decorated again in `text`.
    pub(super) fn color(&mut self, text: Snapshot, uncolored: Uncolored, cx: &mut Context<Self>) {
        let has_colors = || {
            let shown = self.editor.read(cx).decorations(self.colors.layer);
            shown.is_some_and(|shown| !shown.is_empty())
        };
        if uncolored.code.is_empty() && self.colors.job.is_none() && !has_colors() {
            return;
        }
        self.colors.waiting.push((text, uncolored));
        self.start_coloring(cx);
    }

    fn start_coloring(&mut self, cx: &mut Context<Self>) {
        if self.colors.job.is_some() || self.colors.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.colors.waiting);
        let colored = cx.background_spawn(async move {
            let colored = waiting.into_iter();
            colored
                .map(|(text, uncolored)| Colored::new(text, uncolored))
                .collect::<Vec<_>>()
        });
        self.colors.job = Some(cx.spawn(async move |this, cx| {
            let colored = colored.await;
            this.update(cx, |this, cx| {
                this.colors.job = None;
                this.show_colors(colored, cx);
                this.start_coloring(cx);
            })
            .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
        }));
    }

    fn show_colors(&mut self, colored: Vec<Colored>, cx: &mut Context<Self>) {
        let layer = self.colors.layer;
        let style = self.context.style.clone();
        let result = self.editor.update(cx, |editor, cx| {
            let Some(shown) = editor.decorations(layer) else {
                return Ok(());
            };
            let buffer = editor.buffer().read(cx);
            let mut shown = shown.map(&buffer.changes_since(shown.base()), &buffer.snapshot());
            for colored in colored {
                let changes = buffer.changes_since(&colored.text);
                let mut tokens = colored.tokens.iter().peekable();
                for range in &colored.ranges {
                    let mut marks = Vec::new();
                    while let Some((token, kind)) =
                        tokens.next_if(|(token, _)| token.start < range.end)
                    {
                        let start = changes.map_offset(token.start, Bias::Right);
                        let end = changes.map_offset(token.end, Bias::Left);
                        if start < end {
                            marks.push(Decoration::mark(start..end, style.token(*kind).clone()));
                        }
                    }
                    shown = shown.splice(widened(range, &changes), marks)?;
                }
            }
            editor.set_decorations(layer, shown, cx);
            Ok::<_, DecorationError>(())
        });
        if let Err(error) = result {
            log::error!("cannot color the code: {error}");
        }
    }

    pub(super) fn clear_colors(&self, editor: &mut Editor, cx: &mut Context<Editor>) {
        let none = DecorationSet::empty(editor.snapshot());
        editor.set_decorations(self.colors.layer, none, cx);
    }
}
