use crate::support::{parse_selection, shown_in, style};
use css::ColorScheme;
use editor::{Bias, Buffer, DecorationSet, Editor, bind_default_keys};
use gpui::{
    AppContext, Context, Entity, Focusable, Modifiers, OperatingSystem, Pixels, PlatformInfo,
    PlatformTarget, Point, TestAppContext, VisualTestContext, point,
};
use markdown_ui::LivePreview;
use theme::Theme;

/// An editor with a live preview in a window.
pub struct PreviewTest<'a> {
    pub editor: Entity<Editor>,
    pub preview: Entity<LivePreview>,
    pub cx: &'a mut VisualTestContext,
}

impl<'a> PreviewTest<'a> {
    pub fn new(marked: &str, cx: &'a mut TestAppContext) -> Self {
        let (text, selection) = parse_selection(marked);
        cx.set_platform_info(PlatformInfo {
            os: OperatingSystem::Mac,
            target: PlatformTarget::Native,
        });
        cx.update(|cx| {
            ui::init(cx);
            bind_default_keys(cx);
            markdown_ui::bind_default_keys(cx);
        });
        let style = style(Theme::builtin(ColorScheme::Light));
        let buffer = cx.new(|_| Buffer::new(&text));
        let look = style.editor_style().clone();
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let editor = Editor::new(buffer, look, window, cx);
            window.focus(&editor.focus_handle(cx), cx);
            editor
        });
        let shown = editor.clone();
        let preview = cx.new(|cx| LivePreview::new(shown, style, |_| None, cx));
        let mut test = Self {
            editor,
            preview,
            cx,
        };
        if let Some(selection) = selection {
            test.edit(|editor, cx| editor.set_selections(selection, cx));
        }
        test.cx.run_until_parked();
        test
    }

    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Editor, &mut Context<Editor>) -> R) -> R {
        let result = self.editor.update(self.cx, f);
        self.cx.run_until_parked();
        result
    }

    pub fn read<R>(&self, f: impl FnOnce(&Editor) -> R) -> R {
        self.cx.read(|cx| f(self.editor.read(cx)))
    }

    pub fn text(&self) -> String {
        self.read(|editor| editor.snapshot().to_string())
    }

    pub fn decorations(&self) -> DecorationSet {
        let layer = self.cx.read(|cx| self.preview.read(cx).layer());
        self.read(|editor| editor.decorations(layer).unwrap().clone())
    }

    pub fn shown(&self) -> String {
        let selections = self.read(|editor| editor.selections().clone());
        shown_in(&self.text(), &self.decorations(), Some(selections))
    }

    /// The left edge of the character at `offset`, half way down the line.
    pub fn position(&self, offset: usize) -> Point<Pixels> {
        let caret = self
            .read(|editor| editor.caret_bounds(offset, Bias::Right))
            .unwrap();
        point(caret.left(), caret.center().y)
    }

    pub fn click(&mut self, position: Point<Pixels>) {
        self.cx.simulate_click(position, Modifiers::none());
        self.cx.run_until_parked();
    }
}
