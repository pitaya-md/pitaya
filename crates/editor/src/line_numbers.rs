use crate::{view::Editor, viewport::VisibleLine};
use gpui::{App, Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun, Window, point};

/// The size of the numbers, relative to the text.
const SCALE: f32 = 0.75;
/// The space between the numbers and the text, in widths of a digit.
const GAP: f32 = 3.5;
/// The space between the edge of the editor and the numbers, in widths of a digit.
const EDGE: f32 = 1.;

/// The numbers in the margin, as they look in one frame.
pub(crate) struct LineNumbers {
    run: TextRun,
    font_size: Pixels,
    digit_width: Pixels,
    digits: usize,
}

/// The number of a line, where it is in the window.
pub(crate) struct PlacedNumber {
    text: ShapedLine,
    origin: Point<Pixels>,
}

impl LineNumbers {
    /// `None` when the editor shows no numbers.
    pub fn new(editor: &Editor, window: &Window) -> Option<Self> {
        let style = editor.style();
        let color = style.line_numbers.filter(|_| !editor.is_single_line())?;
        let font_size = style.text.font_size.to_pixels(window.rem_size()) * SCALE;
        let font = style.text.font();
        let text_system = window.text_system();
        let digit_width = text_system.layout_width(text_system.resolve_font(&font), font_size, '0');
        Some(Self {
            run: TextRun {
                font,
                color,
                ..TextRun::default()
            },
            font_size,
            digit_width,
            digits: editor.snapshot().line_count().ilog10() as usize + 1,
        })
    }

    /// The least space they need beside the text.
    pub fn margin(&self) -> Pixels {
        (self.digit_width * (self.digits as f32 + GAP + EDGE)).ceil()
    }

    /// Ends the numbers of `lines` a little before the text, at the height of its first row.
    /// `column_left` is where the text starts, relative to `origin`.
    pub fn place(
        &self,
        lines: &[VisibleLine],
        origin: Point<Pixels>,
        column_left: Pixels,
        window: &Window,
    ) -> Vec<PlacedNumber> {
        let right = column_left - self.digit_width * GAP;
        lines
            .iter()
            .map(|line| {
                let number = SharedString::from(line.number().to_string());
                let run = TextRun {
                    len: number.len(),
                    ..self.run.clone()
                };
                let text = window
                    .text_system()
                    .shape_line(number, self.font_size, &[run], None);
                let top = line.y + line.layout.first_baseline() - text.ascent;
                PlacedNumber {
                    origin: origin + point(right - text.width, top),
                    text,
                }
            })
            .collect()
    }
}

impl PlacedNumber {
    pub fn paint(&self, window: &mut Window, cx: &mut App) {
        let height = self.text.ascent + self.text.descent;
        let painted = self
            .text
            .paint(self.origin, height, TextAlign::Left, None, window, cx);
        if let Err(error) = painted {
            log::error!("cannot paint a line number: {error}");
        }
    }
}
