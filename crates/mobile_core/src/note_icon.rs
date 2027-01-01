use icons::IconName;
use usvg::{Group, Node, Options, Tree, tiny_skia_path::PathSegment};

/// An icon as lines, in a frame of 1 by 1.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteIcon {
    pub steps: Vec<IconStep>,
    /// Their ends and corners are round.
    pub stroke_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum IconStep {
    Move {
        x: f32,
        y: f32,
    },
    Line {
        x: f32,
        y: f32,
    },
    Curve {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x: f32,
        y: f32,
    },
    Close,
}

impl NoteIcon {
    pub(crate) fn new(icon: IconName) -> Self {
        let mut drawing = Self {
            steps: Vec::new(),
            stroke_width: 0.,
        };
        match Tree::from_str(icon.svg(), &Options::default()) {
            Ok(tree) => drawing.add(tree.root(), 1. / tree.size().width()),
            Err(error) => log::error!("the icon {icon:?} does not show: {error}"),
        }
        drawing
    }

    fn add(&mut self, group: &Group, scale: f32) {
        for node in group.children() {
            let path = match node {
                Node::Group(group) => {
                    self.add(group, scale);
                    continue;
                }
                Node::Path(path) => path,
                Node::Image(_) | Node::Text(_) => continue,
            };
            let transform = path.abs_transform().post_scale(scale, scale);
            if let Some(stroke) = path.stroke() {
                self.stroke_width = stroke.width().get() * transform.get_scale().0;
            }
            let Some(lines) = path.data().clone().transform(transform) else {
                continue;
            };
            let mut at = (0., 0.);
            self.steps.extend(lines.segments().map(|segment| {
                let (step, end) = match segment {
                    PathSegment::MoveTo(end) => (IconStep::Move { x: end.x, y: end.y }, end),
                    PathSegment::LineTo(end) => (IconStep::Line { x: end.x, y: end.y }, end),
                    PathSegment::QuadTo(middle, end) => {
                        let step = curve(at, (middle.x, middle.y), (end.x, end.y));
                        (step, end)
                    }
                    PathSegment::CubicTo(first, second, end) => {
                        let step = IconStep::Curve {
                            x1: first.x,
                            y1: first.y,
                            x2: second.x,
                            y2: second.y,
                            x: end.x,
                            y: end.y,
                        };
                        (step, end)
                    }
                    PathSegment::Close => return IconStep::Close,
                };
                at = (end.x, end.y);
                step
            }));
        }
    }
}

/// The same curve with two points in the middle instead of one.
pub(crate) fn curve(from: (f32, f32), middle: (f32, f32), to: (f32, f32)) -> IconStep {
    let toward = |from: f32, to: f32| from + (to - from) * 2. / 3.;
    IconStep::Curve {
        x1: toward(from.0, middle.0),
        y1: toward(from.1, middle.1),
        x2: toward(to.0, middle.0),
        y2: toward(to.1, middle.1),
        x: to.0,
        y: to.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_of_the_app_is_lines_inside_its_frame() {
        for icon in IconName::ALL {
            let drawn = NoteIcon::new(*icon);
            assert!(!drawn.steps.is_empty(), "{icon:?}");
            for step in &drawn.steps {
                let (x, y) = match *step {
                    IconStep::Move { x, y }
                    | IconStep::Line { x, y }
                    | IconStep::Curve { x, y, .. } => (x, y),
                    IconStep::Close => continue,
                };
                assert!(
                    (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y),
                    "{icon:?}"
                );
            }
        }
    }
}
