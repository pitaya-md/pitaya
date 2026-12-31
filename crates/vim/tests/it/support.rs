use editor::{Buffer, Editor, EditorStyle, Selection};
use gpui::{
    AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    TestAppContext, TextStyle, VisualTestContext, Window, div, px, size,
};
use pretty_assertions::assert_eq;
use vim::{Mode, Vim};

/// The test text system gives every character 0.6 times the font size.
const CHAR: f32 = 6.;
const LINE: f32 = 20.;

struct Host {
    editor: Entity<Editor>,
    vim: Entity<Vim>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .child(self.vim.clone())
    }
}

pub struct VimTest<'a> {
    pub editor: Entity<Editor>,
    pub vim: Entity<Vim>,
    pub cx: &'a mut VisualTestContext,
}

impl<'a> VimTest<'a> {
    /// An editor 40 characters wide and 10 lines high. `|` in the text is the caret.
    pub fn new(text: &str, cx: &'a mut TestAppContext) -> Self {
        cx.update(|cx| {
            ui::init(cx);
            editor::bind_default_keys(cx);
        });
        let caret = text.find('|').unwrap_or(0);
        let buffer = cx.new(|_| Buffer::new(&text.replacen('|', "", 1)));
        let style = EditorStyle {
            text: TextStyle {
                font_size: px(CHAR / 0.6).into(),
                line_height: px(LINE).into(),
                ..TextStyle::default()
            },
            ..EditorStyle::default()
        };
        let (host, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| Editor::new(buffer, style, window, cx));
            editor.update(cx, |editor, cx| {
                editor.set_selections(Selection::caret(caret), cx);
            });
            window.focus(&editor.focus_handle(cx), cx);
            let vim = cx.new(|cx| Vim::new(editor.clone(), "  ".into(), window, cx));
            Host { editor, vim }
        });
        cx.simulate_resize(size(px(CHAR * 40.), px(LINE * 10.)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let (editor, vim) = host.read_with(&*cx, |it, _| (it.editor.clone(), it.vim.clone()));
        Self { editor, vim, cx }
    }

    /// Types text, with keys that type none in angle brackets: `dw`, `ix<escape>`, `<ctrl-r>`.
    /// `‹` and `›` type the angle brackets themselves.
    pub fn keys(&mut self, keys: &str) -> &mut Self {
        let mut rest = keys;
        while let Some(first) = rest.chars().next() {
            let key = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'));
            match key.filter(|(name, _)| name.len() > 1 && !name.contains(' ')) {
                Some((name, after)) => {
                    self.cx.simulate_keystrokes(name);
                    rest = after;
                }
                None => {
                    let typed = match first {
                        '‹' => '<',
                        '›' => '>',
                        first => first,
                    };
                    self.cx.simulate_input(&typed.to_string());
                    rest = &rest[first.len_utf8()..];
                }
            }
        }
        self
    }

    pub fn mode(&self) -> Mode {
        self.vim.read_with(&*self.cx, |vim, _| vim.mode())
    }

    /// The text with `|` at the caret, or with a selection in `[` and `]`.
    pub fn state(&self) -> String {
        self.editor.read_with(&*self.cx, |editor, _| {
            let mut text = editor.snapshot().to_string();
            for selection in editor.selections().iter().collect::<Vec<_>>().iter().rev() {
                let range = selection.range();
                if range.is_empty() {
                    text.insert(range.start, '|');
                } else {
                    text.insert(range.end, ']');
                    text.insert(range.start, '[');
                }
            }
            text
        })
    }

    pub fn set(&mut self, text: &str) {
        let caret = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        self.keys("<escape><escape>");
        self.editor.update(self.cx, |editor, cx| {
            let all = 0..editor.snapshot().len();
            editor
                .buffer()
                .clone()
                .update(cx, |buffer, cx| buffer.edit([(all, text)], cx))
                .unwrap();
            editor.set_selections(Selection::caret(caret), cx);
        });
        self.cx.run_until_parked();
    }
}

/// Presses keys in a text and compares what it becomes, one row for each case.
#[track_caller]
pub fn check(cases: &[(&str, &str, &str)], cx: &mut TestAppContext) {
    let mut test = VimTest::new("|", cx);
    for (before, keys, after) in cases {
        test.set(before);
        test.keys(keys);
        assert_eq!(test.state(), *after, "`{keys}` in {before:?}");
    }
}
