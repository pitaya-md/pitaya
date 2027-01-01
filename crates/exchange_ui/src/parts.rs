//! What the dialog of every import has: the new folder, how far the import is, and what came of it.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, AsyncWindowContext, Context, Div, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Styled, Task, WeakEntity,
    Window, div, px,
};
use import::{Added, Fitted, LeftOut, Progress, Table, fit};
use live_index::LiveIndex;
use notes_index::Snapshot;
use property_ui::VaultProperties;
use settings_ui::DialogHeader;
use ui::{Button, ButtonVariant, Label, ProgressBar, TextField, ThemeContext, Tone, rems_from_px};
use vault::{Vault, VaultPath};
use workspace::{OpenVault, Workspace};

const TICK: Duration = Duration::from_millis(50);
const WIDTH: f32 = 520.;
const MOST_LEFT_OUT_SHOWN: usize = 20;

/// Asks for the file or folder to import and gives it to `open`.
pub(crate) fn choose<F: Future<Output = ()>>(
    options: PathPromptOptions,
    failure: &'static str,
    open: impl FnOnce(PathBuf, WeakEntity<Workspace>, AsyncWindowContext) -> F + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let chosen = cx.prompt_for_paths(options);
    cx.spawn_in(window, async move |this, cx| {
        let chosen = match chosen.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            Ok(Err(error)) => {
                this.update(cx, |this, cx| this.report(failure, &error, cx))
                    .ok();
                None
            }
            Ok(Ok(None)) | Err(_) => None,
        };
        if let Some(chosen) = chosen {
            open(chosen, this, cx.clone()).await;
        }
    })
    .detach();
}

/// The files of the open vault, and what its index knows once it read all notes.
pub(crate) async fn vault_and_index(
    vault: &Entity<OpenVault>,
    cx: &mut AsyncWindowContext,
) -> Result<(Vault, Snapshot)> {
    let (files, settled) = cx.update(|_, cx| {
        let files = vault.read(cx).vault().clone();
        let index = LiveIndex::of(vault, cx);
        (files, index.update(cx, |index, _| index.settled()))
    })?;
    let index = settled
        .await
        .context("The notes of this vault are not read")?;
    Ok((files, index))
}

/// Finds or defines the properties of the vault that the databases in `tables` need.
pub(crate) async fn add_properties(
    tables: Vec<Table>,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncWindowContext,
) -> Result<(Vec<Vec<Fitted>>, Added)> {
    if tables.iter().all(|table| table.columns.is_empty()) {
        return Ok((vec![Vec::new(); tables.len()], Added::default()));
    }
    let added = cx.update(|_, cx| {
        VaultProperties::of(vault, cx).update(cx, |properties, cx| {
            properties.change(
                move |schema, types, factory| fit(&tables, schema, types, factory),
                cx,
            )
        })
    })?;
    Ok(added.await?)
}

/// Takes the properties out again, after an import that did not finish.
pub(crate) async fn remove_properties(
    added: Added,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    if added.is_empty() {
        return Ok(());
    }
    let removed = cx.update(|_, cx| {
        VaultProperties::of(vault, cx).update(cx, |properties, cx| {
            properties.change(move |schema, types, _| added.remove(schema, types), cx)
        })
    })?;
    Ok(removed.await?)
}

/// Draws the view again and again, for as long as the task lives.
pub(crate) fn tick<T: 'static>(cx: &Context<T>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}

/// The field for the new folder, with a free name that comes from `name`.
pub(crate) fn folder_field(
    name: &str,
    vault: &Entity<OpenVault>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextField> {
    let name = VaultPath::parse(name).ok();
    let name = name.map(|name| vault.read(cx).files().available_path(&name));
    cx.new(|cx| {
        let mut field = TextField::new("Folder", window, cx);
        if let Some(name) = name {
            field.set_text(name.as_str(), cx);
        }
        field
    })
}

/// The folder that the user typed, or what is wrong with it.
pub(crate) fn typed_folder(
    field: &Entity<TextField>,
    vault: &Entity<OpenVault>,
    cx: &App,
) -> Result<VaultPath, String> {
    let text = field.read(cx).text(cx);
    let path = VaultPath::parse(text.trim().trim_matches('/'));
    let path = path.map_err(|error| match error {
        vault::PathError::Empty => "Name the new folder".to_owned(),
        error => error.to_string(),
    })?;
    if !path.is_followed() || path.is_config() {
        return Err("A folder that starts with a dot is hidden".to_owned());
    }
    if vault.read(cx).files().contains(&path) {
        return Err(format!("“{path}” is there already. Choose another name"));
    }
    Ok(path)
}

pub(crate) fn labeled_folder(field: &Entity<TextField>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .child(Label::new("New folder in this vault").weight(FontWeight::MEDIUM))
        .child(field.clone())
}

/// What is imported, and how much it is.
pub(crate) fn source_title(
    name: String,
    notes: usize,
    others: usize,
    change: Option<Button>,
) -> Div {
    let notes = count(notes, "note");
    let files = match others {
        0 => notes,
        others => format!("{notes} and {}", count(others, "other file")),
    };
    let name = div()
        .flex_1()
        .min_w_0()
        .child(heading(name))
        .child(Label::new(files).tone(Tone::Secondary));
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(12.))
        .child(name)
        .children(change)
}

pub(crate) fn heading(text: String) -> Div {
    div()
        .text_size(rems_from_px(18.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

pub(crate) fn problem_line(problem: &str, cx: &App) -> Div {
    div()
        .text_color(cx.theme().colors.error_text)
        .child(problem.to_owned())
}

/// A bar with the share of the files that are written, and a button that stops the import.
pub(crate) fn running(
    progress: &Arc<Progress>,
    count: usize,
    text: String,
) -> impl IntoElement + use<> {
    let share = progress.done() as f32 / count.max(1) as f32;
    let progress = progress.clone();
    let stop = Button::new("stop", "Cancel").on_click(move |_, _, _| progress.cancel());
    busy("Importing", share, text, stop)
}

/// A bar that fills, what it says, and the button that stops it.
pub(crate) fn busy(label: &'static str, share: f32, text: String, stop: Button) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(14.))
        .child(ProgressBar::new("progress", label, share))
        .child(Label::new(text).tone(Tone::Secondary))
        .child(buttons().child(stop.variant(ButtonVariant::Secondary)))
}

/// A part of the result: lines, some with a detail below. Nothing without lines.
pub(crate) fn story_part(
    title: &'static str,
    lines: impl IntoIterator<Item = (String, Option<String>)>,
    cx: &App,
) -> Option<Div> {
    let small = cx.theme().metrics.font_size - px(1.);
    let mut lines = lines.into_iter().peekable();
    lines.peek()?;
    let lines = lines.map(|(line, detail)| {
        let detail = detail.filter(|detail| !detail.is_empty());
        div()
            .child(div().child(line))
            .children(detail.map(|detail| muted(detail, cx).text_size(small)))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(Label::new(title).weight(FontWeight::MEDIUM))
            .children(lines),
    )
}

/// A line for each file that did not come, up to a limit.
pub(crate) fn left_out_lines(left_out: &[LeftOut]) -> Vec<String> {
    let lines = left_out.iter().take(MOST_LEFT_OUT_SHOWN);
    let mut lines: Vec<_> = lines
        .map(|file| format!("{}: {}", file.path, file.reason))
        .collect();
    let hidden = left_out.len() - lines.len();
    if hidden > 0 {
        lines.push(format!("and {hidden} more"));
    }
    lines
}

pub(crate) fn imported_title(folder: &VaultPath, notes: usize, others: usize) -> String {
    let verb = if notes == 1 { "is" } else { "are" };
    match others {
        0 => format!("{} {verb} in “{folder}”", count(notes, "note")),
        others => format!(
            "{} and {} are in “{folder}”",
            count(notes, "note"),
            count(others, "other file")
        ),
    }
}

/// The dialog around its title and its content.
pub(crate) fn frame(focus: &FocusHandle, header: DialogHeader, content: impl IntoElement) -> Div {
    div()
        .track_focus(focus)
        .w(rems_from_px(WIDTH))
        .max_w_full()
        .min_h_0()
        .p(rems_from_px(20.))
        .flex()
        .flex_col()
        .gap(rems_from_px(18.))
        .child(header)
        .child(content)
}

/// Text that may need more than one line.
pub(crate) fn muted(text: String, cx: &App) -> Div {
    div().text_color(cx.theme().colors.text_muted).child(text)
}

pub(crate) fn buttons() -> Div {
    div().flex().justify_end().gap(rems_from_px(8.))
}

pub(crate) fn count(number: usize, name: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {name}{plural}")
}
