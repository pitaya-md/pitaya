//! What the dialogs of imports have in common.

use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use gpui::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, Div, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled,
    WeakEntity, Window, div, px,
};
use import::{Added, Fitted, LeftOut, Table, fit};
use property_ui::VaultProperties;
use settings_ui::DialogHeader;
use ui::{Button, Label, TextField, ThemeContext, Tone, rems_from_px};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::apps::OtherApp;

const WIDTH: f32 = 520.;
const MOST_LEFT_OUT_SHOWN: usize = 20;

/// Asks for the file or folder to import and gives it to `open`.
pub(crate) fn choose<F: Future<Output = ()>>(
    options: PathPromptOptions,
    failure: Text,
    open: impl FnOnce(PathBuf, WeakEntity<Workspace>, AsyncWindowContext) -> F + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let open = async move |chosen: Vec<PathBuf>, this, cx| {
        if let Some(chosen) = chosen.into_iter().next() {
            open(chosen, this, cx).await;
        }
    };
    choose_all(options, failure, open, window, cx);
}

/// Reads what the person chose, away from the screen, and tells them when that fails.
pub(crate) async fn read<T: Send + 'static, E: std::error::Error + Send + Sync + 'static>(
    failure: Text,
    read: impl FnOnce() -> Result<T, E> + Send + 'static,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<Arc<T>> {
    match cx.background_spawn(async move { read() }).await {
        Ok(source) => Some(Arc::new(source)),
        Err(error) => {
            workspace
                .update(cx, |workspace, cx| workspace.report(failure, &error, cx))
                .ok();
            None
        }
    }
}

/// Does the same as [`choose`] for several files.
pub(crate) fn choose_all<F: Future<Output = ()>>(
    options: PathPromptOptions,
    failure: Text,
    open: impl FnOnce(Vec<PathBuf>, WeakEntity<Workspace>, AsyncWindowContext) -> F + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let chosen = cx.prompt_for_paths(options);
    cx.spawn_in(window, async move |this, cx| {
        let chosen = match chosen.await {
            Ok(Ok(Some(paths))) => Some(paths),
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

/// Finds or defines the properties of the vault that the databases in `tables` need.
pub(crate) async fn add_properties(
    tables: Vec<Table>,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncApp,
) -> Result<(Vec<Vec<Fitted>>, Added)> {
    if tables.iter().all(|table| table.columns.is_empty()) {
        return Ok((vec![Vec::new(); tables.len()], Added::default()));
    }
    let added = cx.update(|cx| {
        VaultProperties::of(vault, cx).update(cx, |properties, cx| {
            properties.change(
                move |schema, types, factory| fit(&tables, schema, types, factory),
                cx,
            )
        })
    });
    Ok(added.await?)
}

/// Takes the properties out again, after an import that did not finish.
pub(crate) async fn remove_properties(
    added: Added,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncApp,
) -> Result<()> {
    if added.is_empty() {
        return Ok(());
    }
    let removed = cx.update(|cx| {
        VaultProperties::of(vault, cx).update(cx, |properties, cx| {
            properties.change(move |schema, types, _| added.remove(schema, types), cx)
        })
    });
    Ok(removed.await?)
}

/// The field for the folder: that of an earlier import, or a free name that comes from `name`.
pub(crate) fn folder_field(
    name: &str,
    earlier: Option<&VaultPath>,
    vault: &Entity<OpenVault>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextField> {
    let name = VaultPath::parse(name).ok();
    let name = name.map(|name| vault.read(cx).files().available_path(&name));
    let name = earlier.cloned().or(name);
    cx.new(|cx| {
        let mut field = TextField::new(tr!("Folder"), window, cx);
        if let Some(name) = name {
            field.set_text(name.as_str(), cx);
        }
        field
    })
}

/// The folder that the user typed, or what is wrong with it.
pub(crate) fn typed_folder(
    field: &Entity<TextField>,
    earlier: Option<&VaultPath>,
    vault: &Entity<OpenVault>,
    cx: &App,
) -> Result<VaultPath, String> {
    let text = field.read(cx).text(cx);
    let path = VaultPath::parse(text.trim().trim_matches('/'));
    let path = path.map_err(|error| match error {
        vault::PathError::Empty => tr!("Name the folder").into(),
        error => error.to_string(),
    })?;
    if !path.is_followed() || path.is_config() {
        return Err(tr!("A folder that starts with a dot is hidden").to_string());
    }
    if Some(&path) != earlier && vault.read(cx).files().contains(&path) {
        return Err(tr!("“{path}” is there already. Choose another name"));
    }
    Ok(path)
}

pub(crate) fn labeled_folder(field: &Entity<TextField>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(6.))
        .child(Label::new(tr!("Folder in this vault")).weight(FontWeight::MEDIUM))
        .child(field.clone())
}

/// What is imported, and how much it is.
pub(crate) fn source_title(
    app: OtherApp,
    name: String,
    notes: usize,
    others: usize,
    change: Option<Button>,
    cx: &App,
) -> Div {
    let files = files(notes, others);
    let name = div()
        .flex_1()
        .min_w_0()
        .child(heading(name))
        .child(Label::new(files).tone(Tone::Secondary));
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(12.))
        .child(app.icon(cx))
        .child(name)
        .children(change)
}

pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(rems_from_px(18.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

pub(crate) fn problem_line(problem: &str, cx: &App) -> Div {
    div()
        .text_color(cx.theme().colors.error_text)
        .child(problem.to_owned())
}

/// A part of the result: lines, some with a detail below. Nothing without lines.
pub(crate) fn story_part(
    title: Text,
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
        lines.push(tr!("and {hidden} more"));
    }
    lines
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
pub(crate) fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(cx.theme().colors.text_muted)
        .child(text.into())
}

pub(crate) fn buttons() -> Div {
    div().flex().justify_end().gap(rems_from_px(8.))
}

pub(crate) fn notes(count: usize) -> String {
    tr!(count, one: "{count} note", other: "{count} notes")
}

/// How much comes or came.
pub(crate) fn files(count: usize, others: usize) -> String {
    let others = (others > 0).then(|| {
        let count = others;
        tr!(count, one: "{count} other file", other: "{count} other files")
    });
    match (count, others) {
        (0, Some(others)) => others,
        (_, None) => notes(count),
        (_, Some(others)) => tr!("{notes} and {others}", notes = notes(count)),
    }
}
