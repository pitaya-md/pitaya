use std::ops::Range;

use jiff::Zoned;
use markdown::Date;
use note_text::commands::{
    Answer, CommandError, Edited, ListForm, NewBlock, Note, TableCommand, TextStyle, change_table,
    indent, insert_block, insert_image, outdent, toggle_heading, toggle_link, toggle_list,
    toggle_quote, toggle_style, toggle_task, toggle_task_done, turn_into_text,
};
use text::{ChangeSet, LineEnding, Selection, Selections, Snapshot};

/// Runs a command by the name that the app knows it by. `Ok(None)` when there is no such command, or
/// when it has nothing to say about the place of the cursor.
pub(crate) fn run(name: &str, note: Note, at: &Selections) -> Answer {
    match name {
        "format.bold" => toggle_style(note, at, TextStyle::Strong),
        "format.italic" => toggle_style(note, at, TextStyle::Emphasis),
        "format.strikethrough" => toggle_style(note, at, TextStyle::Strikethrough),
        "format.inline-code" => toggle_style(note, at, TextStyle::Code),
        "format.inline-math" => toggle_style(note, at, TextStyle::Math),
        "format.link" => toggle_link(note, at),
        "format.image" => insert_image(note, at),
        "format.heading-1" => toggle_heading(note, at, 1),
        "format.heading-2" => toggle_heading(note, at, 2),
        "format.heading-3" => toggle_heading(note, at, 3),
        "format.unordered-list" => toggle_list(note, at, ListForm::Bulleted),
        "format.ordered-list" => toggle_list(note, at, ListForm::Numbered),
        "format.task-list" => toggle_task(note, at),
        "format.toggle-task-done" => toggle_task_done(note, at, today()),
        "format.blockquote" => toggle_quote(note, at),
        "format.code-block" => insert_block(note, at, NewBlock::Code),
        "format.math-block" => insert_block(note, at, NewBlock::Math),
        "format.callout" => insert_block(note, at, NewBlock::Callout("note")),
        "format.table" => insert_block(note, at, NewBlock::Table),
        "editor.turn-into-text" => turn_into_text(note, at),
        "mobile.indent" => indent(note, at),
        "mobile.outdent" => outdent(note, at),
        _ => match name.strip_prefix("table.").and_then(table_command) {
            Some(command) => change_table(note, at, command),
            None => Ok(None),
        },
    }
}

fn table_command(name: &str) -> Option<TableCommand> {
    Some(match name {
        "add-row-above" => TableCommand::AddRowAbove,
        "add-row-below" => TableCommand::AddRowBelow,
        "add-row-end" => TableCommand::AddRowAtEnd,
        "add-column-left" => TableCommand::AddColumnLeft,
        "add-column-right" => TableCommand::AddColumnRight,
        "add-column-end" => TableCommand::AddColumnAtEnd,
        "align-left" => TableCommand::AlignLeft,
        "align-center" => TableCommand::AlignCenter,
        "align-right" => TableCommand::AlignRight,
        "duplicate-row" => TableCommand::DuplicateRow,
        "duplicate-column" => TableCommand::DuplicateColumn,
        "move-row-up" => TableCommand::MoveRowUp,
        "move-row-down" => TableCommand::MoveRowDown,
        "move-column-left" => TableCommand::MoveColumnLeft,
        "move-column-right" => TableCommand::MoveColumnRight,
        "delete-row" => TableCommand::DeleteRow,
        "delete-column" => TableCommand::DeleteColumn,
        "clear-cell" => TableCommand::ClearCell,
        "delete" => TableCommand::Delete,
        _ => return None,
    })
}

/// Puts a horizontal rule below the line of the cursor, away from its text, which it would make a
/// heading.
pub(crate) fn insert_rule(text: &Snapshot, at: usize, line_ending: LineEnding) -> Answer {
    let line = text.line_range(text.row_at(at));
    let line_break = line_ending.as_str();
    let before = match text.slice(line.clone()).trim().is_empty() {
        true => String::new(),
        false => line_break.repeat(2),
    };
    let rule = format!("{before}---{line_break}");
    let cursor = line.end + rule.len();
    edited(text, line.end..line.end, rule, cursor)
}

/// Puts texts around the selected one, with the cursor before the second.
pub(crate) fn insert(text: &Snapshot, at: Selection, before: &str, after: &str) -> Answer {
    let range = at.range();
    let new = format!("{before}{}{after}", text.slice(range.clone()));
    let cursor = range.start + new.len() - after.len();
    edited(text, range, new, cursor)
}

/// Puts a text in the place of another, with the cursor after it.
pub(crate) fn replace(text: &Snapshot, range: Range<usize>, new: String) -> Answer {
    let cursor = range.start + new.len();
    edited(text, range, new, cursor)
}

fn edited(text: &Snapshot, range: Range<usize>, new: String, cursor: usize) -> Answer {
    let changes = ChangeSet::new(text, [(range, new)]).map_err(CommandError::from)?;
    Ok(Some(Edited {
        changes,
        selections: Selection::caret(cursor).into(),
    }))
}

pub(crate) fn today() -> Option<Date> {
    let now = Zoned::now();
    let number = |value: i8| u8::try_from(value).ok();
    Date::new(
        u16::try_from(now.year()).ok()?,
        number(now.month())?,
        number(now.day())?,
    )
}
