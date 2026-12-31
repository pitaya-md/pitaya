use crate::{
    blocks::{self, LinkArea, LinkClicks},
    callout::CalloutKind,
    commands::complete_task,
    inline::{ImageReference, InlineElement},
    open_link::LinkTarget,
    style::MarkdownStyle,
};
use editor::{ChangeSet, DecorationRef, EditKind, Editor, Widget, WidgetContext};
use gpui::{
    AnyElement, App, Context, ElementId, IntoElement, Modifiers, Pixels, Resource, SharedString,
    Styled, div, px, size,
};
use markdown::ConflictSide;
use rustc_hash::FxHashMap;
use std::{ops::Range, sync::Arc};

type ResolveImage = dyn Fn(&str) -> Option<Resource> + Send + Sync;
type ToggleFold = dyn Fn(usize, &mut App) + Send + Sync;
type OpenLink = dyn Fn(usize, &Modifiers, &mut App) + Send + Sync;
type IsMissing = dyn Fn(&LinkTarget) -> bool + Send + Sync;
type CopyCode = dyn Fn(usize, &mut App) + Send + Sync;
type KeepSides = dyn Fn(usize, KeptSides, &mut App) + Send + Sync;

/// What stays of a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptSides {
    One(ConflictSide),
    Both,
}

/// What a preview needs besides the note: its look, and what connects it to the application.
#[derive(Clone)]
pub struct PreviewContext {
    pub(super) style: Arc<MarkdownStyle>,
    resolve_image: Arc<ResolveImage>,
    toggle_fold: Arc<ToggleFold>,
    open_link: Arc<OpenLink>,
    copy_code: Arc<CopyCode>,
    keep_sides: Arc<KeepSides>,
    is_missing: Arc<IsMissing>,
}

impl PreviewContext {
    pub fn new(
        style: Arc<MarkdownStyle>,
        resolve_image: impl Fn(&str) -> Option<Resource> + Send + Sync + 'static,
    ) -> Self {
        Self {
            style,
            resolve_image: Arc::new(resolve_image),
            toggle_fold: Arc::new(|_, _| {}),
            open_link: Arc::new(|_, _, _| {}),
            copy_code: Arc::new(|_, _| {}),
            keep_sides: Arc::new(|_, _, _| {}),
            is_missing: Arc::new(|_| false),
        }
    }

    /// `toggle` gets the position of the callout whose fold button was clicked.
    pub fn on_toggle_fold(self, toggle: impl Fn(usize, &mut App) + Send + Sync + 'static) -> Self {
        Self {
            toggle_fold: Arc::new(toggle),
            ..self
        }
    }

    /// `open` gets the position of a picture or a card that was clicked and is a link. A picture
    /// takes the command key, except in the reading view.
    pub fn on_open_link(
        self,
        open: impl Fn(usize, &Modifiers, &mut App) + Send + Sync + 'static,
    ) -> Self {
        Self {
            open_link: Arc::new(open),
            ..self
        }
    }

    /// `copy` gets the position of the code block whose copy button was clicked.
    pub fn on_copy_code(self, copy: impl Fn(usize, &mut App) + Send + Sync + 'static) -> Self {
        Self {
            copy_code: Arc::new(copy),
            ..self
        }
    }

    /// `keep` gets the position of the conflict that the person decides.
    pub fn on_keep_sides(
        self,
        keep: impl Fn(usize, KeptSides, &mut App) + Send + Sync + 'static,
    ) -> Self {
        Self {
            keep_sides: Arc::new(keep),
            ..self
        }
    }

    /// `is_missing` tells which links lead to nothing. It runs for each link that is drawn, so it
    /// must be quick.
    pub fn with_missing_links(
        self,
        is_missing: impl Fn(&LinkTarget) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            is_missing: Arc::new(is_missing),
            ..self
        }
    }

    pub(super) fn is_missing(&self, target: &LinkTarget) -> bool {
        (self.is_missing)(target)
    }

    pub(super) fn style(&self) -> &Arc<MarkdownStyle> {
        &self.style
    }

    pub(super) fn set_style(&mut self, style: Arc<MarkdownStyle>) {
        self.style = style;
    }
}

/// Names widgets by what they show. Those that show the same are told apart by a number, which a
/// widget keeps when its part of the note is decorated again.
#[derive(Default)]
pub(super) struct WidgetKeys {
    reusable: FxHashMap<SharedString, Vec<u64>>,
    next: u64,
}

impl WidgetKeys {
    pub fn reuse<'a>(&mut self, replaced: impl Iterator<Item = DecorationRef<'a>>) {
        self.reusable.clear();
        for widget in replaced.filter_map(|decoration| decoration.kind().widget()) {
            if let ElementId::NamedInteger(name, number) = widget.key() {
                self.reusable.entry(name.clone()).or_default().push(*number);
            }
        }
        for numbers in self.reusable.values_mut() {
            numbers.reverse();
        }
    }

    fn key(&mut self, name: impl Into<SharedString>) -> ElementId {
        let name = name.into();
        let number = self
            .reusable
            .get_mut(&name)
            .and_then(Vec::pop)
            .unwrap_or_else(|| {
                self.next += 1;
                self.next
            });
        ElementId::NamedInteger(name, number)
    }
}

/// Wraps the shared blocks for the editor.
pub(super) struct Widgets<'a> {
    pub context: &'a PreviewContext,
    pub keys: &'a mut WidgetKeys,
}

impl Widgets<'_> {
    /// Empty room of a `width` in the text.
    pub fn space(&mut self, width: Pixels) -> Widget {
        let key = self.keys.key("space");
        Widget::new(key, move |_, _, _| div().w(width).into_any_element())
            .estimated_size(size(width, px(0.)))
    }

    /// What tells that the link before it leaves the vault.
    pub fn external_link(&mut self) -> Widget {
        let style = self.context.style.clone();
        let estimate = size(style.parts.label_size, style.parts.label_size);
        Widget::new(self.keys.key("external"), move |_, _, _| {
            blocks::external_link(&style).into_any_element()
        })
        .estimated_size(estimate)
    }

    pub fn bullet(&mut self) -> Widget {
        let style = self.context.style.clone();
        let estimate = size(style.parts.bullet_size, style.parts.bullet_size);
        Widget::new(self.keys.key("bullet"), move |_, _, _| {
            blocks::bullet(&style).into_any_element()
        })
        .estimated_size(estimate)
    }

    pub fn checkbox(&mut self, is_checked: bool) -> Widget {
        let style = self.context.style.parts.checkbox.clone();
        let estimate = size(style.size, style.size);
        let name = if is_checked { "done" } else { "to do" };
        Widget::new(self.keys.key(name), move |context, window, cx| {
            let editor = context.editor.clone();
            let marker = context.range.clone();
            let task = window.is_a11y_active().then(|| {
                let editor = editor.read(cx);
                let text = editor.snapshot();
                let line = text.line_range(text.row_at(marker.end));
                editor.visible_text(marker.end..line.end)
            });
            blocks::checkbox(is_checked, task, &style, move |_, _, cx| {
                editor.update(cx, |editor, cx| {
                    toggle_task(editor, marker.clone(), is_checked, cx);
                });
            })
            .into_any_element()
        })
        .estimated_size(estimate)
    }

    pub fn rule(&mut self) -> Widget {
        let style = self.context.style.clone();
        let estimate = size(
            style.editor_style().max_text_width.unwrap_or(px(0.)),
            style.parts.line_height,
        );
        Widget::new(self.keys.key("rule"), move |context, _, _| {
            blocks::rule(&style, context.available_width).into_any_element()
        })
        .estimated_size(estimate)
    }

    /// `link` is the length of the source before the widget when a click opens it.
    pub fn element(&mut self, element: InlineElement, link: Option<usize>) -> Widget {
        let open = link.map(|len| (len, self.context.open_link.clone()));
        // A card has no text for the caret, so a plain click has nothing else to do there.
        let is_card = matches!(element, InlineElement::Note(_));
        let linked = move |element: AnyElement, context: &WidgetContext| {
            let Some((len, open)) = open.clone() else {
                return element;
            };
            let link = context.range.start.saturating_sub(len);
            let open = move |link: usize, modifiers: &Modifiers, cx: &mut App| {
                open(link, modifiers, cx);
            };
            let clicks = LinkClicks::new(!context.is_reading && !is_card, open);
            LinkArea::new("link", element, move |_| Some(link), clicks).into_any_element()
        };
        match element {
            InlineElement::Image(image) => self.image(image, linked),
            InlineElement::Note(target) => {
                let style = self.context.style.clone();
                let estimate = size(px(120.), style.parts.line_height);
                let key = self.keys.key(format!("note {target}"));
                let target = SharedString::from(target);
                Widget::new(key, move |context, _, _| {
                    let card = blocks::note_card(target.clone(), &style);
                    linked(card.into_any_element(), context)
                })
                .estimated_size(estimate)
            }
        }
    }

    pub fn copy_button(&mut self, label: SharedString) -> Widget {
        let style = self.context.style.clone();
        let copy = self.context.copy_code.clone();
        let key = self.keys.key(format!("copy {label}"));
        let name = label.clone();
        Widget::new(key, move |context, window, cx| {
            let (copy, start) = (copy.clone(), context.range.start);
            let height = context.text_style.line_height_in_pixels(window.rem_size());
            let copy = move |cx: &mut App| copy(start, cx);
            let place = size(context.available_width, height);
            blocks::copy_button(label.clone(), &style, place, copy, window, cx)
        })
        .read_as(move |_| name.to_string())
        .estimated_size(size(px(0.), px(0.)))
    }

    pub fn conflict_title(&mut self, kind: &CalloutKind, side: ConflictSide) -> Widget {
        let style = self.context.style.clone();
        let kind = kind.clone();
        let title = blocks::conflict_side_name(side);
        let estimate = size(style.parts.icon_size * 1.5, style.parts.icon_size);
        let color = style.callout(&kind).color;
        let key = self.keys.key(format!("conflict {title} {color}"));
        Widget::new(key, move |_, _, _| {
            blocks::callout_icon(&kind, Some(title.into()), &style).into_any_element()
        })
        .read_as(move |_| title.to_owned())
        .estimated_size(estimate)
    }

    /// `distance` is the length of the conflict before the widget.
    pub fn conflict_buttons(&mut self, side: ConflictSide, distance: usize) -> Widget {
        let keep = self.context.keep_sides.clone();
        let name = blocks::conflict_side_name(side);
        let key = self.keys.key(format!("keep {name} {distance}"));
        Widget::new(key, move |context, window, cx| {
            if context.editor.read(cx).is_read_only() {
                return div().into_any_element();
            }
            let keep = keep.clone();
            let conflict = context.range.start.saturating_sub(distance);
            let height = context.text_style.line_height_in_pixels(window.rem_size());
            let keep = move |kept, cx: &mut App| keep(conflict, kept, cx);
            blocks::conflict_buttons(side, context.available_width, height, keep).into_any_element()
        })
        .estimated_size(size(px(0.), px(0.)))
    }

    fn image(
        &mut self,
        image: ImageReference,
        linked: impl Fn(AnyElement, &WidgetContext) -> AnyElement + Send + Sync + 'static,
    ) -> Widget {
        let style = self.context.style.clone();
        let resource = (self.context.resolve_image)(&image.destination);
        let estimate = blocks::image_size(&image, &style);
        let key = self.keys.key(format!(
            "image {} {:?} {}",
            image.destination, image.size, image.alt
        ));
        Widget::new(key, move |context, window, cx| {
            let width = context.available_width;
            let image = blocks::image(&image, resource.clone(), &style, width, window, cx);
            linked(image, context)
        })
        .estimated_size(estimate)
    }

    pub fn callout_icon(&mut self, kind: &CalloutKind, has_title: bool) -> Widget {
        let style = self.context.style.clone();
        let kind = kind.clone();
        let label = (!has_title).then(|| kind.label());
        let estimate = size(style.parts.icon_size * 1.5, style.parts.icon_size);
        let key = self.keys.key(format!(
            "callout {} {} {}",
            kind.name(),
            label.as_deref().unwrap_or_default(),
            style.callout(&kind).color
        ));
        Widget::new(key, move |_, _, _| {
            blocks::callout_icon(&kind, label.clone(), &style).into_any_element()
        })
        .estimated_size(estimate)
    }

    /// `callout` is where the marker of the callout starts.
    pub fn fold_button(
        &mut self,
        kind: &CalloutKind,
        is_collapsed: bool,
        distance: usize,
    ) -> Widget {
        let style = self.context.style.clone();
        let toggle = self.context.toggle_fold.clone();
        let kind = kind.clone();
        let estimate = size(style.parts.icon_size * 1.5, style.parts.icon_size);
        let key = self.keys.key(format!(
            "fold {} {is_collapsed} {distance} {}",
            kind.name(),
            style.callout(&kind).color
        ));
        Widget::new(key, move |context, _, _| {
            let toggle = toggle.clone();
            let callout = context.range.start.saturating_sub(distance);
            blocks::fold_button(&kind, is_collapsed, &style, move |_, _, cx| {
                toggle(callout, cx);
            })
            .into_any_element()
        })
        .estimated_size(estimate)
    }
}

/// Flips the character between the brackets of a task marker, as one undo step.
fn toggle_task(
    editor: &mut Editor,
    marker: Range<usize>,
    is_checked: bool,
    cx: &mut Context<Editor>,
) {
    let text = editor.snapshot();
    let is_marker = marker.end <= text.len() && {
        let shown = text.slice(marker.clone());
        shown.starts_with('[') && shown.ends_with(']') && shown.ends_with(" ]") != is_checked
    };
    if editor.is_read_only() || !is_marker {
        return;
    }
    let selections = editor.selections().clone();
    let edits = complete_task(&text.to_string(), marker, is_checked, date_picker::today());
    let toggled = ChangeSet::new(text, edits);
    let result = toggled.and_then(|changes| {
        editor.buffer().clone().update(cx, |buffer, cx| {
            buffer.transact(changes, EditKind::Other, selections.clone(), selections, cx)
        })
    });
    if let Err(error) = result {
        log::error!("cannot change the task: {error}");
    }
}
