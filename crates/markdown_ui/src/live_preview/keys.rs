use super::LivePreview;
use crate::{
    actions::*,
    commands::{
        Answer, CommandError, ListForm, NewBlock, Note, TableCommand, TableCopy, TextStyle,
        break_line_in_cell, change_table, copy_cells, copy_table, delete_selected_parts,
        edit_table, fit_cell, indent, insert_block, insert_image, insert_line_break,
        insert_newline, next_cell, next_row, outdent, paste_cells, paste_link, previous_cell,
        toggle_heading, toggle_link, toggle_list, toggle_math, toggle_quote, toggle_style,
        toggle_task, toggle_task_done, turn_into_text,
    },
};
use editor::{
    Editor, Selections,
    actions::{Backspace, Copy, Cut, InsertNewline, InsertTab, Paste},
};
use gpui::{Action, App, ClipboardItem, Context, WeakEntity};

/// Makes the editor answer the actions that know Markdown.
pub(super) fn listen(
    editor: &mut Editor,
    preview: &WeakEntity<LivePreview>,
    cx: &mut Context<Editor>,
) {
    editor.set_cell_edits(fit_cell);
    let edited = preview.clone();
    editor.on_table_edit(move |edit, cx| {
        run(&edited, cx, |note, at| edit_table(note, at, edit));
    });
    let mut keys = Keys {
        editor,
        preview,
        cx,
    };
    keys.on::<InsertNewline>(|note, at| in_table_or(note, at, next_row, insert_newline));
    keys.on::<InsertLineBreak>(|note, at| {
        in_table_or(note, at, break_line_in_cell, insert_line_break)
    });
    keys.on::<InsertTab>(|note, at| in_table_or(note, at, next_cell, indent));
    keys.on::<Outdent>(|note, at| in_table_or(note, at, previous_cell, outdent));
    keys.on::<ToggleStrong>(|note, at| toggle_style(note, at, TextStyle::Strong));
    keys.on::<ToggleEmphasis>(|note, at| toggle_style(note, at, TextStyle::Emphasis));
    keys.on::<ToggleStrikethrough>(|note, at| toggle_style(note, at, TextStyle::Strikethrough));
    keys.on::<ToggleHighlight>(|note, at| toggle_style(note, at, TextStyle::Highlight));
    keys.on::<ToggleCode>(|note, at| toggle_style(note, at, TextStyle::Code));
    keys.on::<ToggleLink>(toggle_link);
    keys.on::<ToggleTask>(toggle_task);
    keys.on::<ToggleTaskDone>(|note, at| toggle_task_done(note, at, date_picker::today()));
    keys.on::<ToggleHeading1>(|note, at| toggle_heading(note, at, 1));
    keys.on::<ToggleHeading2>(|note, at| toggle_heading(note, at, 2));
    keys.on::<ToggleHeading3>(|note, at| toggle_heading(note, at, 3));
    keys.on::<ToggleHeading4>(|note, at| toggle_heading(note, at, 4));
    keys.on::<ToggleHeading5>(|note, at| toggle_heading(note, at, 5));
    keys.on::<ToggleHeading6>(|note, at| toggle_heading(note, at, 6));
    keys.on::<ToggleBulletedList>(|note, at| toggle_list(note, at, ListForm::Bulleted));
    keys.on::<ToggleNumberedList>(|note, at| toggle_list(note, at, ListForm::Numbered));
    keys.on::<ToggleQuote>(toggle_quote);
    keys.on::<TurnIntoText>(turn_into_text);
    keys.on::<ToggleMath>(toggle_math);
    keys.on::<InsertCodeBlock>(|note, at| insert_block(note, at, NewBlock::Code));
    keys.on::<InsertMathBlock>(|note, at| insert_block(note, at, NewBlock::Math));
    keys.on::<InsertCallout>(|note, at| insert_block(note, at, NewBlock::Callout("note")));
    keys.on_with::<InsertCalloutOf>(|InsertCalloutOf(kind), note, at| {
        insert_block(note, at, NewBlock::Callout(kind))
    });
    keys.on::<InsertTable>(|note, at| insert_block(note, at, NewBlock::Table));
    keys.on::<InsertImage>(insert_image);
    listen_in_tables(&mut keys);
    keys.on_view::<ToggleFold>(LivePreview::toggle_folds);
    keys.on_view::<Unfold>(LivePreview::unfold);
    keys.on_view::<FoldAll>(LivePreview::fold_all);
    keys.on_view::<UnfoldAll>(LivePreview::unfold_all);
    let preview = preview.clone();
    editor.on_action::<Paste>(
        move |_, _, cx| {
            let pasted = cx.read_from_clipboard().and_then(|item| item.text());
            match pasted {
                Some(pasted) => {
                    let takes_cells = takes_cells(&preview, cx);
                    run(&preview, cx, |note, at| {
                        if takes_cells && let Some(edited) = paste_cells(note.clone(), at, &pasted)?
                        {
                            return Ok(Some(edited));
                        }
                        paste_link(note, at, &pasted)
                    });
                }
                None => cx.propagate(),
            }
        },
        cx,
    );
}

/// Whether what is pasted can go into cells: not in source mode, and not over whole rows.
fn takes_cells(preview: &WeakEntity<LivePreview>, cx: &App) -> bool {
    preview.upgrade().is_some_and(|preview| {
        let editor = preview.read(cx).editor.read(cx);
        let selection = editor.selections().primary().range();
        let text = editor.snapshot();
        let is_in_line = text.row_at(selection.start) == text.row_at(selection.end);
        !editor.is_source() && (is_in_line || editor.selects_cells())
    })
}

fn listen_in_tables(keys: &mut Keys) {
    keys.on_copy::<CopyTableAsMarkdown>(|note, at| copy_table(note, at, TableCopy::Markdown));
    keys.on_copy::<CopyTable>(|note, at| copy_table(note, at, TableCopy::Cells));
    keys.on_copy::<CopyTableRow>(|note, at| copy_table(note, at, TableCopy::Row));
    keys.on_copy::<CopyTableColumn>(|note, at| copy_table(note, at, TableCopy::Column));
    keys.on_copy_cells();
    keys.on_delete();
    keys.on_cut();

    macro_rules! on {
        ($($action:ident => $command:ident,)*) => {$(
            keys.on::<$action>(|note, at| change_table(note, at, TableCommand::$command));
        )*};
    }
    on! {
        AddTableRowAbove => AddRowAbove,
        AddTableRowBelow => AddRowBelow,
        AddTableRowAtEnd => AddRowAtEnd,
        AddTableColumnLeft => AddColumnLeft,
        AddTableColumnRight => AddColumnRight,
        AddTableColumnAtEnd => AddColumnAtEnd,
        DuplicateTableRow => DuplicateRow,
        DuplicateTableColumn => DuplicateColumn,
        MoveTableRowUp => MoveRowUp,
        MoveTableRowDown => MoveRowDown,
        MoveTableColumnLeft => MoveColumnLeft,
        MoveTableColumnRight => MoveColumnRight,
        AlignTableColumnLeft => AlignLeft,
        AlignTableColumnCenter => AlignCenter,
        AlignTableColumnRight => AlignRight,
        ClearTableCell => ClearCell,
        DeleteTableRow => DeleteRow,
        DeleteTableColumn => DeleteColumn,
        DeleteTable => Delete,
    }
}

/// A key that means something else in a table.
fn in_table_or(
    note: Note,
    at: &Selections,
    in_table: fn(Note, &Selections) -> Answer,
    elsewhere: fn(Note, &Selections) -> Answer,
) -> Answer {
    match in_table(note.clone(), at)? {
        Some(edited) => Ok(Some(edited)),
        None => elsewhere(note, at),
    }
}

struct Keys<'a, 'b> {
    editor: &'a mut Editor,
    preview: &'a WeakEntity<LivePreview>,
    cx: &'a mut Context<'b, Editor>,
}

impl Keys<'_, '_> {
    fn on<A: Action>(&mut self, command: impl Fn(Note, &Selections) -> Answer + 'static) {
        let preview = self.preview.clone();
        self.editor
            .on_action::<A>(move |_, _, cx| run(&preview, cx, &command), self.cx);
    }

    /// Like [`Self::on`], for an action that says more than which one it is.
    fn on_with<A: Action>(&mut self, command: impl Fn(&A, Note, &Selections) -> Answer + 'static) {
        let preview = self.preview.clone();
        let listener = move |action: &A, _: &mut gpui::Window, cx: &mut App| {
            run(&preview, cx, |note: Note, at: &Selections| {
                command(action, note, at)
            });
        };
        self.editor.on_action::<A>(listener, self.cx);
    }

    fn on_copy<A: Action>(&mut self, copy: fn(&Note, &Selections) -> Option<String>) {
        let preview = self.preview.clone();
        self.editor.on_action::<A>(
            move |_, _, cx| {
                if !write_copy(&preview, copy, cx) {
                    cx.propagate();
                }
            },
            self.cx,
        );
    }

    /// Copies the selected cells, and leaves other text to the editor.
    fn on_copy_cells(&mut self) {
        let preview = self.preview.clone();
        self.editor.on_action::<Copy>(
            move |_, _, cx| {
                if !write_cells(&preview, cx) {
                    cx.propagate();
                }
            },
            self.cx,
        );
    }

    /// Deletes selected rows and columns, and leaves other text to the editor.
    fn on_delete(&mut self) {
        let preview = self.preview.clone();
        self.editor.on_action::<Backspace>(
            move |_, _, cx| {
                if selects_cells(&preview, cx) {
                    run(&preview, cx, delete_selected_parts);
                } else {
                    cx.propagate();
                }
            },
            self.cx,
        );
    }

    /// Cuts the selected cells, and leaves other text to the editor.
    fn on_cut(&mut self) {
        let preview = self.preview.clone();
        self.editor.on_action::<Cut>(
            move |_, window, cx| {
                if write_cells(&preview, cx) {
                    window.dispatch_action(Box::new(Backspace), cx);
                } else {
                    cx.propagate();
                }
            },
            self.cx,
        );
    }

    /// For actions that leave the text as it is.
    fn on_view<A: Action>(
        &mut self,
        command: impl Fn(&mut LivePreview, &mut Context<LivePreview>) + 'static,
    ) {
        let preview = self.preview.clone();
        self.editor.on_action::<A>(
            move |_, _, cx| {
                preview
                    .update(cx, &command)
                    .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
            },
            self.cx,
        );
    }
}

/// Copies the block of cells that the editor would delete.
fn write_cells(preview: &WeakEntity<LivePreview>, cx: &mut App) -> bool {
    selects_cells(preview, cx) && write_copy(preview, copy_cells, cx)
}

fn selects_cells(preview: &WeakEntity<LivePreview>, cx: &App) -> bool {
    preview
        .upgrade()
        .is_some_and(|preview| preview.read(cx).editor.read(cx).selects_cells())
}

fn write_copy(
    preview: &WeakEntity<LivePreview>,
    copy: fn(&Note, &Selections) -> Option<String>,
    cx: &mut App,
) -> bool {
    let copied = preview.update(cx, |preview, cx| {
        let editor = preview.editor.read(cx);
        if editor.is_reading() || editor.is_composing() {
            return None;
        }
        let selections = editor.selections().clone();
        let note = preview.note(cx).ok()?;
        copy(&note, &selections)
    });
    let Ok(Some(copied)) = copied else {
        return false;
    };
    cx.write_to_clipboard(ClipboardItem::new_string(copied));
    true
}

/// Runs a command on the note, or leaves the action to others when the command does not answer.
fn run(
    preview: &WeakEntity<LivePreview>,
    cx: &mut App,
    command: impl FnOnce(Note, &Selections) -> Answer,
) {
    let answered = preview.update(cx, |preview, cx| preview.run(command, cx));
    match answered {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => cx.propagate(),
        Ok(Err(error)) => {
            log::error!("cannot change the note: {error}");
            cx.propagate();
        }
        Err(error) => {
            log::debug!("the preview is gone: {error}");
            cx.propagate();
        }
    }
}

impl LivePreview {
    fn note(&self, cx: &App) -> Result<Note, CommandError> {
        let buffer = self.editor.read(cx).buffer().read(cx);
        let text = buffer.snapshot();
        let line_ending = buffer.line_ending();
        match self.current() {
            Some(preview) => Note::new(&text, preview.document().clone(), line_ending),
            None => Note::parse(&text, line_ending),
        }
    }

    /// Whether the command answered. It is not asked while an input method is composing text.
    fn run(
        &mut self,
        command: impl FnOnce(Note, &Selections) -> Answer,
        cx: &mut Context<Self>,
    ) -> Result<bool, CommandError> {
        let editor = self.editor.read(cx);
        if !editor.accepts_typing() || editor.is_composing() {
            return Ok(false);
        }
        let note = self.note(cx)?;
        let selections = editor.selections().clone();
        let Some(edited) = command(note, &selections)? else {
            return Ok(false);
        };
        self.editor.update(cx, |editor, cx| {
            if edited.changes.is_empty() {
                editor.set_selections(edited.selections, cx);
                Ok(())
            } else {
                editor.apply(edited.changes, edited.selections, cx)
            }
        })?;
        Ok(true)
    }
}
