use crate::{
    change::Bias,
    history::EditKind,
    selection::{Selection, Selections},
    view::{Editor, report},
};
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window,
};
use std::{ops::Range, sync::Arc};

impl Editor {
    /// Keeps the text that an input method is composing and ends the composition.
    pub(crate) fn finish_composition(&mut self, cx: &mut Context<Self>) {
        if self.display.compositions.is_empty() {
            return;
        }
        self.display.compositions.clear();
        self.composed_over.clear();
        self.buffer()
            .update(cx, |buffer, _| buffer.end_undo_group());
        cx.notify();
    }

    pub(crate) fn primary_index(&self) -> usize {
        let primary = self.selections.primary();
        self.selections
            .iter()
            .position(|selection| selection == primary)
            .unwrap_or_default()
    }

    fn primary_composition(&self) -> Option<Range<usize>> {
        let compositions = &self.display.compositions;
        compositions
            .get(self.primary_index())
            .or(compositions.first())
            .cloned()
    }

    /// The ranges that text input replaces, one per caret. Input methods only know the primary
    /// selection, so a range they ask for is applied to the others at the same distance.
    fn input_targets(&self, requested: Option<Range<usize>>) -> Vec<Range<usize>> {
        let targets = if self.display.compositions.is_empty() {
            self.selections
                .iter()
                .map(|selection| selection.range())
                .collect::<Vec<_>>()
        } else {
            self.display.compositions.to_vec()
        };
        let Some(requested) = requested else {
            return targets;
        };
        let text = &self.display.text;
        let requested = text.range_from_utf16(&requested);
        let primary = &targets[self.primary_index().min(targets.len() - 1)];
        let start_distance = requested.start as isize - primary.start as isize;
        let end_distance = requested.end as isize - primary.end as isize;
        let mut replaced_to = self.display.start;
        targets
            .iter()
            .map(|target| {
                let start = target.start.saturating_add_signed(start_distance);
                let end = target.end.saturating_add_signed(end_distance);
                let start = text.clip_offset(start, Bias::Left).max(replaced_to);
                let end = text.clip_offset(end, Bias::Right).max(start);
                replaced_to = end;
                start..end
            })
            .collect()
    }

    /// Replaces each target with `text`. `selected` is relative to the inserted text.
    fn replace_targets(
        &mut self,
        targets: &[Range<usize>],
        text: &str,
        selected: Range<usize>,
        kind: EditKind,
        cx: &mut Context<Self>,
    ) -> Vec<Range<usize>> {
        let text: Arc<str> = text.into();
        let edits = targets.iter().map(|target| (target.clone(), text.clone()));
        let mut fitted = self.fit_to_tables(edits.collect());
        let line_break = self.buffer().read(cx).line_ending().as_str();
        let mut shift = 0isize;
        let inserted = targets
            .iter()
            .zip(&mut fitted)
            .map(|(target, parts)| {
                let mut inserted = target.start..target.start;
                for (index, (range, text)) in parts.iter_mut().enumerate() {
                    let start = range.start.saturating_add_signed(shift);
                    if index == 0 {
                        inserted = start..start + text.len();
                        if self.needs_line_above(range, text) {
                            *text = format!("{line_break}{text}").into();
                            inserted.start += line_break.len();
                            inserted.end += line_break.len();
                        }
                    }
                    shift += text.len() as isize - range.len() as isize;
                }
                inserted
            })
            .collect::<Vec<_>>();
        let mut selections = inserted.iter().map(|inserted| {
            let is_changed = inserted.len() != text.len();
            let place = |offset: usize| match offset {
                offset if is_changed && offset == text.len() => inserted.end,
                offset => (inserted.start + offset).min(inserted.end),
            };
            Selection::new(place(selected.start), place(selected.end)).with_affinity(Bias::Left)
        });
        let primary = self.primary_index().min(targets.len() - 1);
        let mut others = selections.by_ref().collect::<Vec<_>>();
        let after = Selections::new(others.swap_remove(primary), others);
        report(self.transact_fitted(fitted, kind, |_| after, cx));
        inserted
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.sync(cx);
        let text = &self.display.text;
        let range = text.range_from_utf16(&range);
        *adjusted_range = Some(text.range_to_utf16(&range));
        Some(text.slice(range).into_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.sync(cx);
        let primary = self.selections.primary();
        Some(UTF16Selection {
            range: self.display.text.range_to_utf16(&primary.range()),
            reversed: primary.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let range = self.display.text.range_from_utf16(&range);
        self.set_selections(Selection::new(range.start, range.end), cx);
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.primary_composition()?;
        Some(self.display.text.range_to_utf16(&marked))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_composition(cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_item(&item, cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(read) = self.read_typing.clone() {
            let text = text.to_owned();
            window.defer(cx, move |window, cx| read(&text, window, cx));
            return;
        }
        self.sync(cx);
        let is_typed = range.is_none();
        let targets = self.input_targets(range);
        let is_alone = targets
            .iter()
            .all(|target| !self.needs_line_above(target, text));
        if !is_typed || !is_alone || !self.type_pair(&targets, text, cx) {
            let text = self.with_own_line_breaks(text, cx);
            let end = text.len()..text.len();
            self.replace_targets(&targets, &text, end, EditKind::Typing, cx);
        }
        self.finish_composition(cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.inserts_typing() {
            return;
        }
        self.sync(cx);
        let targets = self.input_targets(range);
        let selected = selected.map_or(text.len()..text.len(), |selected| {
            let start = byte_offset(text, selected.start);
            start..byte_offset(text, selected.end).max(start)
        });
        if self.display.compositions.is_empty() {
            let selected = self.selections.iter();
            let selected = selected.map(|it| self.display.text.slice(it.range()).into());
            self.composed_over = selected.collect();
            self.buffer()
                .update(cx, |buffer, _| buffer.start_undo_group());
        }
        let inserted = self.replace_targets(&targets, text, selected, EditKind::Typing, cx);
        self.display.compositions = inserted.into();
        if text.is_empty() {
            self.finish_composition(cx);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.display.text.range_from_utf16(&range);
        let start = self.caret_bounds(range.start, Bias::Right)?;
        match self.caret_bounds(range.end, Bias::Left) {
            Some(end) if end.origin.y == start.origin.y && end.left() > start.left() => {
                Some(Bounds::from_corners(start.origin, end.bottom_right()))
            }
            _ => Some(start),
        }
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.display.text.range_from_utf16(&range);
        self.selected_bounds(range)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (offset, _) = self.offset_for_position(point)?;
        Some(self.display.text.offset_to_utf16(offset))
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.sync(cx);
        Some(self.display.text.offset_to_utf16(self.display.text.len()))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.accepts_typing()
    }
}

fn byte_offset(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        if units >= utf16_offset {
            return index;
        }
        units += character.len_utf16();
    }
    text.len()
}
