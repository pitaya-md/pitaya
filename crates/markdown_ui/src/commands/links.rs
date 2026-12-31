use super::{
    Answer, Note,
    note::{Edits, moved},
    styles::Field,
};
use editor::{Selection, Selections};
use markdown::{Inline, InlineKind, LinkTarget};
use std::ops::Range;

/// Makes the selected text or the word at the caret a link and puts the caret where its address
/// goes. A link becomes its text again.
pub fn toggle_link(note: Note, selections: &Selections) -> Answer {
    let mut edits = Edits::new();
    let mut carets = Vec::new();
    for selection in selections.iter() {
        let toggled = note.toggle_link_at(selection);
        carets.push((selection, toggled.as_ref().and_then(|(_, caret)| *caret)));
        edits.extend(toggled.into_iter().flat_map(|(edits, _)| edits));
    }
    let place = |changes: &editor::ChangeSet| {
        selections.transform(|selection| {
            let caret = carets.iter().find(|(from, _)| *from == selection);
            match caret.and_then(|(_, caret)| *caret) {
                Some((offset, distance)) => {
                    let start = moved(Selection::caret(offset), changes).head;
                    Selection::caret(start - distance)
                }
                None => moved(selection, changes),
            }
        })
    };
    let makes_links = carets.iter().any(|(_, caret)| caret.is_some());
    note.try_edit(edits, selections, place, |note, selections| {
        !makes_links
            || selections
                .iter()
                .all(|selection| !selection.is_caret() || note.link_at(selection.range()).is_some())
    })
}

/// Makes the selected text a link to `pasted`. Leaves the key to its usual meaning unless `pasted`
/// is the address of something and every selection is text that can become a link.
pub fn paste_link(note: Note, selections: &Selections, pasted: &str) -> Answer {
    let address = pasted.trim();
    if !is_address(address) {
        return Ok(None);
    }
    let mut edits = Edits::new();
    for selection in selections.iter() {
        let Some(range) = note.linkable(selection) else {
            return Ok(None);
        };
        if is_address(&note.source()[range.clone()]) {
            return Ok(None);
        }
        edits.push((range.start..range.start, "[".to_owned()));
        edits.push((range.end..range.end, format!("]({})", destination(address))));
    }
    let mut linked = note;
    let ends: Vec<_> = edits.iter().map(|(range, _)| range.end).collect();
    let changes = linked.edit(edits)?;
    let selections = selections.transform(|selection| {
        let range = selection.range();
        let end = ends.iter().rfind(|end| **end <= range.end);
        let end = end.copied().unwrap_or(range.end);
        moved(Selection::caret(end), &changes)
    });
    let is_linked = selections
        .iter()
        .all(|caret| linked.link_at(caret.range()).is_some());
    if is_linked {
        linked.finish(selections)
    } else {
        Ok(None)
    }
}

impl Note {
    /// The edits for one selection, and for a new link where the caret goes: how far before the
    /// place that an offset moves to. Nothing for text that cannot have links.
    fn toggle_link_at(&self, selection: Selection) -> Option<(Edits, Option<(usize, usize)>)> {
        let mut range = selection.range();
        if self.is_verbatim_at(range.start) {
            return None;
        }
        if selection.is_caret() {
            range = self.after_line_markers(range.start)..self.after_line_markers(range.end);
        }
        if let Some((field, inline)) = self.link_at(range.clone()) {
            return Some((self.unlink(&field, inline), None));
        }
        if let Some((field, inline)) = self.inline_at(range.clone(), is_opaque) {
            let InlineKind::Autolink(link) = &inline.kind else {
                return None;
            };
            let span = field.section.resolve(inline.span);
            let address = &self.source()[field.section.resolve(link.destination)];
            let text = format!("[]({})", destination(address));
            let distance = text.len() - 1;
            return Some((vec![(span.clone(), text)], Some((span.end, distance))));
        }
        let text = if selection.is_caret() {
            self.field_at(range.start)
                .and_then(|field| self.word_at(&field, range.start))
        } else {
            Some(self.linkable(selection)?)
        };
        let Some(text) = text else {
            let at = range.start;
            return Some((vec![(at..at, "[]()".to_owned())], Some((at, "]()".len()))));
        };
        let selected = &self.source()[text.clone()];
        if is_address(selected) {
            let link = format!("[]({})", destination(selected));
            let distance = link.len() - 1;
            return Some((vec![(text.clone(), link)], Some((text.end, distance))));
        }
        let edits = vec![
            (text.start..text.start, "[".to_owned()),
            (text.end..text.end, "]()".to_owned()),
        ];
        Some((edits, Some((text.end, 1))))
    }

    /// The text of a selection when it is in one paragraph and has no link in it.
    fn linkable(&self, selection: Selection) -> Option<Range<usize>> {
        let mut fields = self.fields_in(selection.range()).into_iter();
        let (field, range) = fields.next()?;
        let has_link = || {
            field.any_in(field.inlines, &range, &|inline| {
                matches!(
                    inline.kind,
                    InlineKind::Link(_) | InlineKind::WikiLink(_) | InlineKind::Autolink(_)
                )
            })
        };
        let is_address = is_address(&self.source()[range.clone()]);
        let is_whole = field.snapped(range.clone()) == range;
        (fields.next().is_none() && is_whole && (is_address || !has_link())).then_some(range)
    }

    /// The Markdown link around a range, edges included.
    fn link_at(&self, range: Range<usize>) -> Option<(Field<'_>, &Inline)> {
        self.inline_at(range, |inline| matches!(inline.kind, InlineKind::Link(_)))
    }

    fn inline_at(
        &self,
        range: Range<usize>,
        is_wanted: impl Fn(&Inline) -> bool,
    ) -> Option<(Field<'_>, &Inline)> {
        let field = self.field_at(range.start)?;
        let is_around = |inline: &Inline| {
            field.section.resolve(inline.span).end >= range.end && is_wanted(inline)
        };
        let inline = field.innermost(field.inlines, range.start, &is_around)?;
        Some((field, inline))
    }

    /// The edits that leave the text of a link, or its address when it has no text.
    fn unlink(&self, field: &Field, inline: &Inline) -> Edits {
        let InlineKind::Link(link) = &inline.kind else {
            return Edits::new();
        };
        let resolve = |span| field.section.resolve(span);
        match link.target {
            LinkTarget::Inline { destination, .. } if link.children.is_empty() => {
                let address = self.source()[resolve(destination)].to_owned();
                vec![(resolve(inline.span), address)]
            }
            _ => vec![
                (resolve(link.opening), String::new()),
                (resolve(link.closing), String::new()),
            ],
        }
    }
}

/// Whether text in an inline is not Markdown text.
fn is_opaque(inline: &Inline) -> bool {
    matches!(
        inline.kind,
        InlineKind::Autolink(_)
            | InlineKind::WikiLink(_)
            | InlineKind::Code(_)
            | InlineKind::Math(_)
            | InlineKind::Comment(_)
            | InlineKind::Html
            | InlineKind::Image(_)
    )
}

/// Whether text is an address with a scheme, such as `https://example.com`, and nothing else.
fn is_address(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character));
    let has_place = rest
        .strip_prefix("//")
        .map_or(scheme == "mailto", |place| !place.is_empty());
    is_scheme && has_place && !rest.is_empty() && !text.contains(char::is_whitespace)
}

/// An address the way a link can hold it.
fn destination(address: &str) -> String {
    let mut depth = 0i32;
    let is_balanced = address.chars().all(|character| {
        depth += i32::from(character == '(') - i32::from(character == ')');
        depth >= 0
    });
    if is_balanced && depth == 0 && !address.starts_with('<') {
        address.to_owned()
    } else {
        format!("<{}>", address.replace('<', "%3C").replace('>', "%3E"))
    }
}
