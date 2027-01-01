use super::widgets::{PreviewContext, WidgetKeys, Widgets};
use crate::style::MarkdownStyle;
use editor::{Decoration, LineStyle, TableStyle};
use gpui::{Pixels, TextAlign};
use markdown::{Alignment, Document};
use note_text::{
    CodeLook, Context, Element, LineLook, LinkTarget, Part, Place, Reveal, code::Code, visit_parts,
};
use std::{ops::Range, sync::Arc};

#[derive(Default)]
pub(super) struct Decorated {
    pub decorations: Vec<Decoration>,
    /// Where the callouts start that can be folded.
    pub folds: Vec<usize>,
    pub code: Vec<Code>,
    pub links: Vec<DecoratedLink>,
}

pub(super) struct DecoratedLink {
    pub start: usize,
    pub target: LinkTarget,
    pub is_missing: bool,
}

impl DecoratedLink {
    pub fn is_other_in(&self, context: &PreviewContext) -> bool {
        self.is_missing != context.is_missing(&self.target)
    }
}

/// Decorates the pieces in `range`.
pub(super) fn decorate(
    source: &str,
    document: &Document,
    range: Range<usize>,
    toggled: &[usize],
    context: &PreviewContext,
    keys: &mut WidgetKeys,
) -> Decorated {
    let mut decorated = Decorated::default();
    let mut widgets = Widgets { context, keys };
    let parts = Context {
        toggled,
        callout_types: context.style.callout_types(),
        is_missing: &|target| context.is_missing(target),
    };
    visit_parts(source, document, range, &parts, &mut |part| {
        decorated.add(part, &context.style, &mut widgets);
    });
    decorated
}

impl Decorated {
    fn add(&mut self, part: Part, style: &MarkdownStyle, widgets: &mut Widgets) {
        let decoration = match part {
            Part::Mark {
                range,
                mark,
                heading_level,
            } => Decoration::mark(range, style.mark(mark, heading_level).clone()),
            Part::Room {
                offset,
                place,
                mark,
                heading_level,
            } => {
                let outset = style.mark(mark, heading_level).outset;
                if outset <= Pixels::ZERO {
                    return;
                }
                Decoration::inline(offset, side(place), widgets.space(outset))
            }
            Part::CalloutTitle { range, kind } => {
                Decoration::mark(range, style.callout(kind).title.clone())
            }
            Part::Line { start, look } => Decoration::line(start, line(look, style).clone()),
            Part::Hidden { range, reveal } => {
                let hidden = Decoration::hide(range);
                match reveal {
                    None => hidden,
                    Some(Reveal::By(scope)) => hidden.revealed_by(scope),
                    Some(Reveal::Throughout(scope)) => hidden.revealed_throughout(scope),
                }
            }
            Part::Indent(range) => Decoration::indent(range),
            Part::Replaced {
                range,
                element,
                revealed_by,
            } => Decoration::replace(range, widget(element, widgets)).revealed_by(revealed_by),
            Part::Inserted {
                offset,
                place,
                element,
            } => Decoration::inline(offset, side(place), widget(element, widgets)),
            Part::Table { range, columns } => {
                let columns = columns.iter().map(|alignment| match alignment {
                    Alignment::None | Alignment::Left => TextAlign::Left,
                    Alignment::Center => TextAlign::Center,
                    Alignment::Right => TextAlign::Right,
                });
                let look = TableStyle {
                    columns: columns.collect(),
                    ..style.table.look.clone()
                };
                Decoration::table(range, look)
            }
            Part::Cell(range) => Decoration::cell(range),
            Part::Gap {
                range,
                revealed_inside,
            } => Decoration::gap(range).revealed_inside(revealed_inside),
            Part::Foldable(start) => {
                self.folds.push(start);
                return;
            }
            Part::Code(code) => {
                self.code.push(code);
                return;
            }
            Part::Link {
                start,
                target,
                is_missing,
            } => {
                self.links.push(DecoratedLink {
                    start,
                    target,
                    is_missing,
                });
                return;
            }
        };
        self.decorations.push(decoration);
    }
}

fn side(place: Place) -> i32 {
    match place {
        Place::Before => -1,
        Place::After => 1,
    }
}

fn line<'a>(look: LineLook, style: &'a MarkdownStyle) -> &'a Arc<LineStyle> {
    match look {
        LineLook::Heading(level) => style.heading(level),
        LineLook::Quote => &style.quote,
        LineLook::Code {
            look,
            is_first,
            is_last,
        } => {
            let lines = match look {
                CodeLook::Text => &style.code,
                CodeLook::Fence => &style.fenced_code,
                CodeLook::Added => &style.added_code,
                CodeLook::Removed => &style.removed_code,
            };
            lines.line(is_first, is_last)
        }
        LineLook::Callout {
            kind,
            is_first,
            is_last,
        } => style.callout(kind).lines.line(is_first, is_last),
        LineLook::Item {
            list,
            marker,
            outer,
            is_first,
        } => {
            let item = style.item(list, marker, outer);
            if is_first { &item.first } else { &item.rest }
        }
        LineLook::TableHeader => &style.table.header,
        LineLook::TableRow => &style.table.cell,
    }
}

fn widget(element: Element, widgets: &mut Widgets) -> editor::Widget {
    match element {
        Element::Inline { element, link } => widgets.element(element, link),
        Element::ExternalLink => widgets.external_link(),
        Element::Rule => widgets.rule(),
        Element::Bullet => widgets.bullet(),
        Element::Checkbox { is_checked } => widgets.checkbox(is_checked),
        Element::CopyButton { language } => widgets.copy_button(language.to_owned().into()),
        Element::CalloutIcon { kind, has_title } => widgets.callout_icon(kind, has_title),
        Element::FoldButton {
            kind,
            is_collapsed,
            distance,
        } => widgets.fold_button(kind, is_collapsed, distance),
        Element::ConflictTitle { kind, side } => widgets.conflict_title(kind, side),
        Element::ConflictButtons { side, distance } => widgets.conflict_buttons(side, distance),
    }
}
