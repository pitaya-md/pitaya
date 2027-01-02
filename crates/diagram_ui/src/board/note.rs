use drawing::{Sheet, new_drawing};
use editor::{Buffer, Selection, Snapshot};
use gpui::{App, AppContext, Context, Entity, Focusable, Window};
use jiff::Timestamp;
use language::tr;
use markdown::{Block, BlockKind, Section};
use serde_json::{Value, json};
use ui::ModalKind;
use uuid::Uuid;
use vault::VaultPath;
use workspace::{Document, Location, Reveal, Workspace};

use super::{DRAWING, DrawingBoard, DrawingDialog, NTH};
use crate::source::Source;

fn now() -> String {
    format!("{:.3}", Timestamp::now())
}

/// Which block of a note it is. A drawing that was copied and pasted has the same id twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Copy {
    pub id: String,
    /// How many blocks with the same id come before.
    pub nth: usize,
}

impl Copy {
    fn state(&self) -> Value {
        json!({ DRAWING: self.id, NTH: self.nth })
    }

    fn subpath(&self) -> String {
        format!("{DRAWING}={}&{NTH}={}", self.id, self.nth)
    }

    pub fn from_subpath(subpath: &str) -> Option<Self> {
        let rest = subpath.strip_prefix(DRAWING)?.strip_prefix('=')?;
        let (id, nth) = rest
            .rsplit_once(&format!("&{NTH}="))
            .and_then(|(id, nth)| Some((id, nth.parse().ok()?)))
            .unwrap_or((rest, 0));
        let id = id.to_owned();
        Some(Self { id, nth })
    }
}

/// Shows a drawing of a note in a tab. A note has one tab for its drawings.
pub(crate) fn open_board(
    workspace: &mut Workspace,
    path: VaultPath,
    copy: &Copy,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let location = Location::new(DrawingBoard::KIND, Some(path), copy.state());
    let reveal = Reveal::Subpath(copy.subpath());
    workspace.pane().clone().update(cx, |pane, cx| {
        pane.open(location, Some(reveal), window, cx);
    });
}

/// Shows a drawing in a window over its note.
pub(crate) fn show_board(
    workspace: &mut Workspace,
    document: Entity<Document>,
    copy: &Copy,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let vault = workspace.vault().downgrade();
    let this = cx.weak_entity();
    let board = cx.new(|cx| DrawingBoard::new(document, vault, this.clone(), &copy.state(), cx));
    let dialog = cx.new(|cx| DrawingDialog::new(board, this, cx));
    let focus = dialog.focus_handle(cx);
    workspace.open_modal(ModalKind::Dialog, tr!("Drawing"), dialog, window, cx);
    window.focus(&focus, cx);
}

/// Puts an empty drawing where the caret is and opens it.
pub(crate) fn insert_drawing(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(note) = workspace.pane().read(cx).active_note() else {
        return;
    };
    let (document, editor) = {
        let note = note.read(cx);
        (note.document().clone(), note.editor().clone())
    };
    let id = Uuid::new_v4().to_string();
    let block = format!(
        "```{}\n{}\n```",
        drawing::LANGUAGE,
        new_drawing(&id, tr!("Drawing").as_str(), &now())
    );
    let is_inserted = editor.update(cx, |editor, cx| {
        let at = editor.selections().primary().range().end;
        let text = editor.snapshot().clone();
        let at = after_block(&text, at);
        let row = text.line_range(text.row_at(at));
        let (at, before) = if text.slice(row.clone()).trim().is_empty() {
            (row.start, "")
        } else {
            (row.end, "\n\n")
        };
        let after = if text.slice(row.end..text.len()).starts_with("\n\n") {
            ""
        } else {
            "\n"
        };
        let below = at + before.len() + block.len() + 1;
        let edit = [(at..at, format!("{before}{block}{after}"))];
        let buffer = editor.buffer().clone();
        let edited = buffer.update(cx, |buffer, cx| buffer.edit(edit, cx));
        if edited.is_ok() {
            editor.set_selections(Selection::caret(below), cx);
        }
        edited
    });
    match is_inserted {
        Ok(()) => show_board(workspace, document, &Copy { id, nth: 0 }, window, cx),
        Err(error) => workspace.report(tr!("The drawing could not be added").as_str(), &error, cx),
    }
}

/// Out of the properties, or of the block at a place that a new fence would break.
fn after_block(text: &Snapshot, at: usize) -> usize {
    let Ok(document) = markdown::Document::parse(&text.to_string()) else {
        return at;
    };
    let properties = document.frontmatter();
    let at = properties.map_or(at, |properties| at.max(properties.range().end));
    let mut ends = document.sections().filter_map(|section| {
        let range = section.range();
        let start = text.line_range(text.row_at(range.start)).start;
        let end = range.start + text.slice(range).trim_end().len();
        let mut blocks = section.blocks().iter();
        let is_around = start <= at && at <= end;
        (is_around && blocks.any(|block| breaks(section, block))).then_some(end)
    });
    ends.next().unwrap_or(at)
}

fn breaks(section: Section, block: &Block) -> bool {
    let breaks_itself = matches!(
        block.kind,
        BlockKind::Code(_)
            | BlockKind::Math(_)
            | BlockKind::Comment(_)
            | BlockKind::Html(_)
            | BlockKind::Table(_)
    );
    let mut children = section.children(block);
    breaks_itself || children.any(|(section, child)| breaks(section, child))
}

/// What the text of a note has of a drawing.
pub(super) struct Found {
    pub copy: Copy,
    pub content: String,
    pub sheet: Sheet,
}

/// The block of a drawing, or of the first one. `known` is what the block had before: blocks with
/// the same id can come and go before it.
fn block(buffer: &Buffer, copy: Option<&Copy>, known: &str) -> Option<(Copy, Source)> {
    let mut sources = Source::drawings(&buffer.snapshot());
    let Some(copy) = copy else {
        let (id, source) = sources.into_iter().next()?;
        return Some((Copy { id, nth: 0 }, source));
    };
    sources.retain(|(id, _)| *id == copy.id);
    let is_known = |(_, source): &(String, Source)| source.content.text == known;
    let nth = if sources.get(copy.nth).is_some_and(is_known) {
        copy.nth
    } else {
        sources.iter().position(is_known).unwrap_or(copy.nth)
    };
    let (id, source) = sources.into_iter().nth(nth)?;
    Some((Copy { id, nth }, source))
}

/// `sheet` is what the board has of the drawing, so that its pictures are not read again.
pub(super) fn find(
    buffer: &Buffer,
    copy: Option<&Copy>,
    known: &str,
    sheet: &Sheet,
) -> Option<Found> {
    let (copy, source) = block(buffer, copy, known)?;
    let content = source.content.text;
    Some(Found {
        copy,
        sheet: sheet
            .parse_again(&content)
            .inspect_err(|error| log::error!("a drawing cannot open: {error}"))
            .ok()?,
        content,
    })
}

/// Writes the change from one sheet to another into the note. When the drawing in the note is
/// different from `known`, it gets only what changed. Returns what the note has then, or `None`
/// when the drawing is gone.
pub(super) fn write(
    buffer: &Entity<Buffer>,
    copy: &Copy,
    known: &str,
    before: &Sheet,
    after: &Sheet,
    cx: &mut App,
) -> Option<Found> {
    let (copy, source) = block(buffer.read(cx), Some(copy), known)?;
    let content = &source.content.text;
    let sheet = if content == known {
        after.clone()
    } else {
        after.onto(before, &before.parse_again(content).ok()?)
    };
    let edits = sheet
        .edits(content, &now())
        .inspect_err(|error| log::error!("a drawing cannot be written: {error}"))
        .ok()?;
    let edits = edits.into_iter().map(|(range, new)| {
        // A line break in JSON is only space, but in the note it could end a quote around it.
        (source.in_note(&range), new.replace(['\n', '\r'], " "))
    });
    let edits: Vec<_> = edits.collect();
    buffer
        .update(cx, |buffer, cx| buffer.edit(edits, cx))
        .inspect_err(|error| log::error!("a drawing cannot be written: {error}"))
        .ok()?;
    find(buffer.read(cx), Some(&copy), "", &sheet)
}
