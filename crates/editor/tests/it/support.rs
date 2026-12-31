use editor::{
    Buffer, Decoration, DecorationSet, Editor, EditorStyle, LayerId, Selection, Selections,
    Snapshot, bind_default_keys,
};
use gpui::{
    AppContext, Context, Edges, Entity, Focusable, OperatingSystem, PlatformInfo, PlatformTarget,
    TestAppContext, TextStyle, VisualTestContext, Window, px, size,
};
use proptest::{prelude::*, sample::Index};
use std::ops::{Deref, DerefMut, Range};

/// The test text system gives every character 0.6 times the font size.
pub const CHAR: f32 = 6.;
pub const LINE: f32 = 20.;

/// An editor in a window 200 characters wide and 10 lines high, without padding.
pub struct EditorTest<'a> {
    pub editor: Entity<Editor>,
    pub buffer: Entity<Buffer>,
    pub cx: &'a mut VisualTestContext,
}

impl Deref for EditorTest<'_> {
    type Target = VisualTestContext;

    fn deref(&self) -> &VisualTestContext {
        self.cx
    }
}

impl DerefMut for EditorTest<'_> {
    fn deref_mut(&mut self) -> &mut VisualTestContext {
        self.cx
    }
}

pub fn test_style() -> EditorStyle {
    EditorStyle {
        text: TextStyle {
            font_size: px(CHAR / 0.6).into(),
            line_height: px(LINE).into(),
            ..TextStyle::default()
        },
        padding: Edges::default(),
        ..EditorStyle::default()
    }
}

impl<'a> EditorTest<'a> {
    /// `text` marks carets with `|` and the fixed end of a selection with `^`.
    pub fn new(text: &str, cx: &'a mut TestAppContext) -> Self {
        Self::with_style(text, test_style(), cx)
    }

    /// An editor that wraps its text after `columns` characters.
    pub fn wrapped(text: &str, columns: usize, cx: &'a mut TestAppContext) -> Self {
        let test = Self::new(text, cx);
        test.simulate_resize(size(px(CHAR * columns as f32 + 0.5), px(LINE * 10.)));
        test.run_until_parked();
        test
    }

    pub fn with_style(text: &str, style: EditorStyle, cx: &'a mut TestAppContext) -> Self {
        Self::on_platform(OperatingSystem::Mac, text, style, cx)
    }

    pub fn on_platform(
        os: OperatingSystem,
        text: &str,
        style: EditorStyle,
        cx: &'a mut TestAppContext,
    ) -> Self {
        Self::open(os, text, cx, |buffer, window, cx| {
            Editor::new(buffer, style, window, cx)
        })
    }

    fn open(
        os: OperatingSystem,
        text: &str,
        cx: &'a mut TestAppContext,
        build: impl FnOnce(Entity<Buffer>, &mut Window, &mut Context<Editor>) -> Editor,
    ) -> Self {
        let (text, selections) = parse_selections(text);
        cx.set_platform_info(PlatformInfo {
            os,
            target: PlatformTarget::Native,
        });
        cx.update(bind_default_keys);
        let buffer = cx.new(|_| Buffer::new(&text));
        let shown = buffer.clone();
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let editor = build(shown, window, cx);
            window.focus(&editor.focus_handle(cx), cx);
            editor
        });
        cx.simulate_resize(size(px(CHAR * 200.), px(LINE * 10.)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let mut test = Self { editor, buffer, cx };
        if let Some(selections) = selections {
            test.edit(|editor, _, cx| editor.set_selections(selections, cx));
        }
        test.run_until_parked();
        test
    }

    pub fn edit<R>(
        &mut self,
        f: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>) -> R,
    ) -> R {
        let editor = self.editor.clone();
        let result = self
            .cx
            .update(|window, cx| editor.update(cx, |editor, cx| f(editor, window, cx)));
        self.cx.run_until_parked();
        result
    }

    pub fn read<R>(&self, f: impl FnOnce(&Editor) -> R) -> R {
        self.cx.read(|cx| f(self.editor.read(cx)))
    }

    pub fn text(&self) -> String {
        self.read(|editor| editor.snapshot().to_string())
    }

    /// The text with its selections marked as in [`Self::new`].
    pub fn state(&self) -> String {
        self.read(|editor| {
            let mut text = editor.snapshot().to_string();
            for selection in editor.selections().iter().collect::<Vec<_>>().iter().rev() {
                let range = selection.range();
                if selection.is_caret() {
                    text.insert(range.start, '|');
                } else if selection.is_reversed() {
                    text.insert(range.end, '^');
                    text.insert(range.start, '|');
                } else {
                    text.insert(range.end, '|');
                    text.insert(range.start, '^');
                }
            }
            text
        })
    }

    pub fn press(&mut self, keystrokes: &str) -> &mut Self {
        self.cx.simulate_keystrokes(keystrokes);
        self
    }

    pub fn layer(&mut self) -> LayerId {
        self.edit(|editor, _, _| editor.add_decoration_layer(0))
    }

    pub fn decorate(&mut self, layer: LayerId, decorations: Vec<Decoration>) {
        self.edit(|editor, _, cx| {
            let set = DecorationSet::new(editor.snapshot(), decorations).unwrap();
            editor.set_decorations(layer, set, cx);
        });
    }
}

fn parse_selections(marked: &str) -> (String, Option<Selections>) {
    let mut text = String::new();
    let mut anchor = None;
    let mut head = None;
    let mut selections = Vec::new();
    for character in marked.chars() {
        match character {
            '^' if head.is_some() => {
                selections.push(Selection::new(text.len(), head.take().unwrap()));
            }
            '^' => anchor = Some(text.len()),
            '|' if anchor.is_some() => {
                selections.push(Selection::new(anchor.take().unwrap(), text.len()));
            }
            '|' => {
                selections.extend(head.replace(text.len()).map(Selection::caret));
            }
            _ => text.push(character),
        }
    }
    selections.extend(head.map(Selection::caret));
    let selections =
        (!selections.is_empty()).then(|| Selections::new(selections.remove(0), selections));
    (text, selections)
}

/// Text that mixes ASCII, multi-byte, combining, emoji, right-to-left and both line breaks.
pub fn text(pieces: Range<usize>) -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        4 => "[a-z]{1,6}",
        2 => Just(" ".to_string()),
        2 => Just("\n".to_string()),
        1 => Just("\r\n".to_string()),
        1 => Just("é".to_string()),
        1 => Just("e\u{301}".to_string()),
        1 => Just("漢字".to_string()),
        1 => Just("👩‍👩‍👧".to_string()),
        1 => Just("🇧🇷".to_string()),
        1 => Just("שלום".to_string()),
        1 => Just("**".to_string()),
        1 => Just("\t".to_string()),
    ];
    prop::collection::vec(piece, pieces).prop_map(|pieces| pieces.concat())
}

pub fn char_boundary(snapshot: &Snapshot, index: &Index) -> usize {
    let mut offset = index.index(snapshot.len() + 1);
    while !snapshot.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Pairs sorted boundaries into ranges that cannot overlap.
pub fn disjoint_ranges(snapshot: &Snapshot, points: &[Index]) -> Vec<Range<usize>> {
    let mut points = points
        .iter()
        .map(|point| char_boundary(snapshot, point))
        .collect::<Vec<_>>();
    points.sort_unstable();
    let mut ranges = points
        .as_chunks()
        .0
        .iter()
        .map(|[start, end]| *start..*end)
        .collect::<Vec<_>>();
    ranges.dedup();
    ranges
}
