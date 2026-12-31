use css::{Color, Gradient};
use theme::TextStyle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Color(Color),
    Gradient(Gradient),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Sides {
    pub const fn all(length: f32) -> Self {
        Self {
            top: length,
            right: length,
            bottom: length,
            left: length,
        }
    }

    pub(crate) fn leading(left: f32) -> Self {
        Self {
            left,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub const fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }
}

/// The text that a line holds and the box around it. The box of a second style on the same line goes
/// inside the padding of the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    pub text: TextStyle,
    /// Each paragraph of a box has a part of its own.
    pub background: Option<Fill>,
    pub corners: Corners,
    pub padding: Sides,
    /// A line inside the edge of the background, which takes no room.
    pub border: Option<LineBorder>,
    /// A bar along the leading edge, inside the background and outside the padding.
    pub leading_bar: Option<LeadingBar>,
    /// Extra indentation of the rows after the first when the line wraps.
    pub hanging_indent: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineBorder {
    pub widths: Sides,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeadingBar {
    pub width: f32,
    pub color: Color,
}

/// One box around several lines, which are drawn one by one.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxLines([LineStyle; 4]);

impl BoxLines {
    pub(crate) fn new(style: &LineStyle) -> Self {
        let line = |is_first: bool, is_last: bool| {
            let mut line = style.clone();
            if !is_first {
                line.padding.top = 0.;
                line.corners.top_left = 0.;
                line.corners.top_right = 0.;
                if let Some(border) = &mut line.border {
                    border.widths.top = 0.;
                }
            }
            if !is_last {
                line.padding.bottom = 0.;
                line.corners.bottom_left = 0.;
                line.corners.bottom_right = 0.;
                if let Some(border) = &mut line.border {
                    border.widths.bottom = 0.;
                }
            }
            line
        };
        Self([
            line(false, false),
            line(true, false),
            line(false, true),
            line(true, true),
        ])
    }

    /// Puts the lines after the first one under the title, which starts after `icon`.
    pub(crate) fn with_title(mut self, icon: f32, gap: f32) -> Self {
        for (index, line) in self.0.iter_mut().enumerate() {
            match index {
                0 | 2 => line.padding.left += icon,
                1 => {
                    line.hanging_indent = icon;
                    line.padding.bottom = gap;
                }
                _ => line.hanging_indent = icon,
            }
        }
        self
    }

    pub(crate) fn set_background(&mut self, background: Fill) {
        for line in &mut self.0 {
            line.background = Some(background);
        }
    }

    pub fn line(&self, is_first: bool, is_last: bool) -> &LineStyle {
        &self.0[Self::place(is_first, is_last)]
    }

    /// Converts each line once, for [`place`](Self::place) to find.
    pub fn map<T>(&self, convert: impl Fn(&LineStyle) -> T) -> [T; 4] {
        self.0.each_ref().map(convert)
    }

    pub const fn place(is_first: bool, is_last: bool) -> usize {
        is_first as usize + 2 * is_last as usize
    }
}
