use language::{Text, tr};
use std::path::Path;

use anyhow::{Context as _, Result};
use database_ui::DatabasePage;
use export::{Canceller, CsvRow, Page, Table, csv, html, pdf, plain_text, read_page, view_rows};
use gpui::{App, AppContext, AsyncApp, Context, Entity, Window};
use note_edit::Progress;
use notes_index::find_picture;
use plugin_ui::Exported;
use property_ui::VaultProperties;
use ui::{Toast, ToastKind};
use vault::{Vault, VaultPath};
use workspace::{HeldError, OpenVault, Workspace};

use crate::write_file::write_file;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Html,
    Pdf,
    Csv,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Pdf => "pdf",
            Self::Csv => "csv",
        }
    }

    /// Takes a while for a PDF, so call it from a background thread.
    fn write(self, content: &Content, canceller: &Canceller) -> Result<Vec<u8>> {
        match (self, content) {
            (_, Content::Rows(rows)) => Ok(csv(rows).into_bytes()),
            (Self::Html, Content::Page(page)) => Ok(html(page, canceller).into_bytes()),
            (Self::Pdf, Content::Page(page)) => Ok(pdf(page, canceller)?),
            (Self::Csv, Content::Page(page)) => {
                let table = page.first_table();
                let table = table.context(tr!("This note has no table"))?;
                Ok(csv(&table_rows(table)).into_bytes())
            }
        }
    }
}

enum Content {
    Page(Page),
    /// Those of a database, as it shows them.
    Rows(Vec<CsvRow>),
}

/// What the user exports.
struct Source {
    vault: Entity<OpenVault>,
    note: VaultPath,
    /// Set when the note is on screen as a database.
    page: Option<Entity<DatabasePage>>,
}

impl Source {
    /// Has what the user typed last.
    async fn read(self, format: Format, cx: &mut AsyncApp) -> Result<Content> {
        if format == Format::Csv
            && let Some(page) = &self.page
            && let Some(rows) = cx.update(|cx| shown_rows(page, &self.vault, cx))
        {
            return Ok(Content::Rows(rows));
        }
        let note = self.note.clone();
        let read = self.vault.update(cx, |vault, cx| {
            vault.while_held(
                vec![note.clone()],
                move |vault| Ok(vault.read(&note)?.text),
                cx,
            )
        });
        let text = read
            .await
            .map_err(|error: HeldError<anyhow::Error>| match error {
                HeldError::Action(error) => error,
                error => anyhow::Error::msg(error.to_string()),
            })?;
        let exported = match format {
            Format::Csv => Exported::default(),
            Format::Html | Format::Pdf => {
                let exported = cx.update(|cx| plugin_ui::exported(&self.vault, text.clone(), cx));
                exported.await
            }
        };
        let note = self.note;
        let read = self.vault.read_with(cx, |vault, cx| {
            let vault = vault.vault().clone();
            cx.background_spawn(async move { page(&vault, &note, &text, &exported) })
        });
        read.await.map(Content::Page)
    }
}

fn shown_rows(
    page: &Entity<DatabasePage>,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> Option<Vec<CsvRow>> {
    let authors = VaultProperties::of(vault, cx).read(cx).authors().clone();
    let ready = page.read(cx).ready(cx)?;
    Some(view_rows(&ready.database, &ready.evaluation, &authors))
}

fn page(vault: &Vault, note: &VaultPath, text: &str, exported: &Exported) -> Result<Page> {
    let (title, _) = note.split_extension();
    let mut picture = |destination: &str| {
        let path = find_picture(vault, note, destination)?;
        vault.read_bytes(&path).ok().map(|picture| picture.bytes)
    };
    Ok(read_page(
        title,
        text,
        &exported.replacements,
        &exported.callouts,
        &mut picture,
    )?)
}

fn table_rows(table: &Table) -> Vec<CsvRow> {
    let rows = std::iter::once(&table.header).chain(&table.rows);
    rows.map(|row| row.iter().map(|cell| plain_text(cell)).collect())
        .collect()
}

const FAILURE: Text = tr!("The Note Was Not Exported");

/// Asks where to, then writes the note of the active tab or the one that is selected in the file
/// tree.
pub(crate) fn export(
    format: Format,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let target = workspace.target(window, cx);
    let Some(note) = target.filter(VaultPath::is_markdown) else {
        let toast = Toast::new(ToastKind::Info, tr!("Open the note to export first"));
        return workspace.show_toast(toast, cx);
    };
    let location = workspace.vault().read(cx).vault().location();
    let location = location.join(note.as_str());
    let folder = location.parent().unwrap_or(&location);
    let name = format!("{}.{}", note.split_extension().0, format.extension());
    let chosen = cx.prompt_for_new_path(folder, Some(&name));
    let source = Source {
        page: workspace.pane().read(cx).active_item().and_then(|item| {
            let page = item.downcast::<DatabasePage>()?;
            (workspace.pane().read(cx).active_path() == Some(&note)).then_some(page)
        }),
        vault: workspace.vault().clone(),
        note,
    };
    cx.spawn_in(window, async move |this, cx| {
        let chosen = match chosen.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(error)) => {
                this.update(cx, |this, cx| this.report(FAILURE, &error, cx))
                    .ok();
                return;
            }
            Ok(Ok(None)) | Err(_) => return,
        };
        let progress = Progress::open(tr!("Exporting…").as_str(), &this, cx);
        let canceller = Canceller::default();
        if let Ok(progress) = &progress {
            let canceller = canceller.clone();
            progress.on_cancel(move || canceller.cancel(), cx);
        }
        let content = source.read(format, cx).await;
        let bytes = cx.background_spawn(async move { format.write(&content?, &canceller) });
        let bytes = bytes.await;
        if progress.is_ok_and(|progress| progress.close(cx)) {
            return;
        }
        let written = cx.background_spawn(async move {
            let bytes = bytes?;
            let path = write_file(&chosen, format.extension(), &bytes);
            path.with_context(|| {
                tr!(
                    "“{display}” could not be written",
                    display = chosen.display()
                )
            })
        });
        let written = written.await;
        this.update(cx, |this, cx| match written {
            Ok(path) => this.show_toast(exported(&path), cx),
            Err(error) => this.report(FAILURE, &format!("{error:#}"), cx),
        })
        .ok();
    })
    .detach();
}

fn exported(path: &Path) -> Toast {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let path = path.to_owned();
    Toast::new(ToastKind::Success, tr!("Exported “{name}”"))
        .action(ui::SHOW_FILE_LABEL, move |_, cx| cx.reveal_path(&path))
}
