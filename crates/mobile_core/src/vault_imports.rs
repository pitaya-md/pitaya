use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use html_markdown::{
    blocks::table_of,
    inline::{Line, Place, Style},
    markdown_of,
};
use import::{
    Findings, ImportError, LeftOut, Names, Progress, Record, Target, csv_records, portable,
};
use markdown::{PropertyChange, Value, patch_frontmatter};
use notes_index::Bookmarks;
use obsidian::{Attachments, Preferences, Source, add_properties, add_templates};
use properties::database::DatabaseConfig;
use serde::{Deserialize, Serialize};
use settings::{VaultFile, VaultSettings};
use vault::{FileName, VaultPath, decode};

use crate::{
    CoreError, OpenVault,
    error::{failed, json, read, refused},
    open_vault::{parse, parse_folder},
};

/// A folder with more files than this is not one that a person chose to import.
const MOST_FILES: usize = 20_000;
const SHOWN_ROWS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Csv,
    Html,
    Pdf,
}

impl Kind {
    fn of(path: &Path) -> Option<Self> {
        let ending = path.extension()?.to_str()?.to_ascii_lowercase();
        match &*ending {
            "csv" => Some(Self::Csv),
            "html" | "htm" => Some(Self::Html),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }
}

/// A file outside of the vault.
#[derive(Serialize)]
struct Incoming {
    path: String,
    name: String,
    /// Absent when it cannot be imported.
    kind: Option<Kind>,
    /// How many a CSV file has below its header.
    rows: usize,
}

impl Incoming {
    fn read(location: &Path) -> Self {
        let kind = Kind::of(location);
        let rows = match kind {
            Some(Kind::Csv) => text_at(location).map_or(0, |text| csv_records(&text).len()),
            _ => 0,
        };
        let name = location.file_name().unwrap_or_default();
        Self {
            path: location.to_string_lossy().into_owned(),
            name: name.to_string_lossy().into_owned(),
            kind,
            rows: rows.saturating_sub(1),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Folder {
    path: String,
    name: String,
    /// Whether Obsidian ever opened it.
    is_obsidian: bool,
    notes: usize,
    attachments: usize,
    templates: usize,
    bookmarks: usize,
    /// Those that can be imported one by one.
    files: Vec<Incoming>,
}

/// What a file would become.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Preview {
    Rows {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
        total: usize,
    },
    Text(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wanted {
    path: String,
    /// The name of the note or of the folder.
    name: String,
    /// Makes every row of a CSV file a note.
    #[serde(default)]
    is_database: bool,
    /// The words of a PDF, which only the system can read.
    #[serde(default)]
    pages: Vec<String>,
}

#[derive(Serialize)]
struct Made {
    /// Absent when the file did not come.
    path: Option<String>,
    notes: usize,
    problem: Option<String>,
}

#[derive(Serialize)]
struct Found {
    text: &'static str,
    count: usize,
    examples: String,
}

#[derive(Serialize)]
struct Missing {
    /// Of a file, or the name of a part of the settings.
    path: String,
    reason: String,
}

impl From<LeftOut> for Missing {
    fn from(left_out: LeftOut) -> Self {
        Self {
            reason: left_out.reason.to_string(),
            path: left_out.path,
        }
    }
}

/// The notes are already in the vault, so a part that fails goes into the report.
fn came<T>(part: &str, result: Result<T, CoreError>, left_out: &mut Vec<Missing>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(CoreError::Failed { reason, .. }) => {
            left_out.push(Missing {
                path: part.to_owned(),
                reason,
            });
            None
        }
    }
}

/// What came into the settings of the vault.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Applied {
    templates: usize,
    bookmarks: usize,
    properties: usize,
    /// Where new attachments go: `note`, or a slash and a folder of the vault.
    attachments: Option<String>,
    daily_notes: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    notes: usize,
    attachments: usize,
    applied: Applied,
    findings: Vec<Found>,
    left_out: Vec<Missing>,
}

/// How far an import is. Another call can read it, and stop it.
#[derive(Default, uniffi::Object)]
pub struct ImportProgress(Arc<Progress>);

/// What is in the vault, or was there already, before its settings follow.
struct Came {
    notes: usize,
    attachments: usize,
    preferences: Preferences,
    findings: Findings<&'static str>,
    left_out: Vec<LeftOut>,
}

#[uniffi::export]
impl ImportProgress {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many files are written.
    pub fn done(&self) -> u32 {
        u32::try_from(self.0.done()).unwrap_or(u32::MAX)
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }
}

fn text_at(location: &Path) -> Result<String, CoreError> {
    let bytes = fs::read(location).map_err(failed)?;
    Ok(decode(bytes).map_err(failed)?.to_string())
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let (mut folders, mut files) = (vec![folder.to_owned()], Vec::new());
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                log::warn!("a folder to import was not read: {error}");
                continue;
            }
        };
        for entry in entries.flatten() {
            let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
            let Some(kind) = entry.file_type().ok().filter(|_| !is_hidden) else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && Kind::of(&entry.path()).is_some() {
                files.push(entry.path());
            }
            if files.len() == MOST_FILES {
                return files;
            }
        }
    }
    files.sort();
    files
}

fn plain(text: &str, place: Place) -> String {
    let mut line = Line::default();
    line.text(Style::default(), text);
    line.markdown(place)
}

fn titled(title: &str, body: &str) -> String {
    format!("# {}\n\n{body}\n", plain(title, Place::Line))
}

fn csv_note(title: &str, text: &str) -> String {
    let rows = csv_records(text).into_iter();
    let cells = |row: Vec<String>| row.iter().map(|cell| plain(cell, Place::Cell)).collect();
    let table = table_of(rows.map(cells).collect());
    titled(title, &table.map(|table| table.text).unwrap_or_default())
}

fn pdf_note(title: &str, pages: &[String]) -> Result<String, CoreError> {
    let pages = pages.iter().enumerate().filter_map(|(index, page)| {
        let lines = page.lines().map(str::trim_end).collect::<Vec<_>>();
        let text = lines.split(|line| line.is_empty());
        let paragraphs = text
            .filter(|lines| !lines.is_empty())
            .map(|lines| plain(&lines.join("\n"), Place::Paragraph));
        let text = paragraphs.collect::<Vec<_>>().join("\n\n");
        (!text.is_empty()).then_some((index + 1, text))
    });
    let pages: Vec<_> = pages.collect();
    let body = match &*pages {
        [] => return Err(refused("This PDF has no text that can be read.")),
        [(_, text)] => text.clone(),
        pages => {
            let pages = pages
                .iter()
                .map(|(number, text)| format!("## Page {number}\n\n{text}"));
            pages.collect::<Vec<_>>().join("\n\n---\n\n")
        }
    };
    Ok(titled(title, &body))
}

/// The notes of a folder whose rows are those of a CSV file, and the note with its views.
fn csv_database(name: &str, text: &str) -> Result<Vec<(VaultPath, String)>, CoreError> {
    let mut records = csv_records(text).into_iter();
    let header = records.next().unwrap_or_default();
    let root = VaultPath::root();
    let mut names = Names::default();
    let mut take = |name: &str| {
        let path = names.take(&root, &portable(name), &[".md"]);
        path.ok_or_else(|| refused("A row has a name that no file can have."))
    };
    let views = [DatabaseConfig::default().change()];
    let views = patch_frontmatter("", &views).map_err(failed)?.apply("");
    let mut files = vec![(take(name)?, views)];
    for (index, row) in records.enumerate() {
        let title = match row.first().map(|title| title.trim()) {
            None | Some("") => format!("Row {}", index + 1),
            Some(title) => title.to_owned(),
        };
        let cells = header.iter().zip(&row).skip(1);
        let cells = cells.filter(|(key, value)| !key.trim().is_empty() && !value.is_empty());
        let properties: Vec<_> = cells
            .map(|(key, value)| PropertyChange::Set {
                key: key.trim().to_owned(),
                value: Value::String(value.clone()),
            })
            .collect();
        let text = format!("# {}\n", plain(&title, Place::Line));
        let patch = patch_frontmatter(&text, &properties).map_err(failed)?;
        files.push((take(&title)?, patch.apply(&text)));
    }
    Ok(files)
}

/// What a folder outside of the vault has to import, as JSON.
#[uniffi::export]
pub fn inspect_import_folder(location: &str) -> Result<String, CoreError> {
    let source = Source::read(Path::new(location)).map_err(failed)?;
    let (preferences, _) = source.preferences();
    json(&Folder {
        path: location.to_owned(),
        name: source.name(),
        is_obsidian: source.has_config(),
        notes: source.note_count(),
        attachments: source.attachment_count(),
        templates: preferences.templates.len(),
        bookmarks: preferences.bookmarks.len(),
        files: files_in(Path::new(location))
            .iter()
            .map(|file| Incoming::read(file))
            .collect(),
    })
}

#[uniffi::export]
pub fn inspect_import_file(location: &str) -> Result<String, CoreError> {
    json(&Incoming::read(Path::new(location)))
}

/// What a CSV or an HTML file would become, as JSON.
#[uniffi::export]
pub fn preview_import_file(location: &str) -> Result<String, CoreError> {
    let location = Path::new(location);
    let text = text_at(location)?;
    if Kind::of(location) == Some(Kind::Html) {
        return json(&Preview::Text(markdown_of(text.as_bytes())));
    }
    let mut records = csv_records(&text).into_iter();
    let header = records.next().unwrap_or_default();
    json(&Preview::Rows {
        header,
        total: records.len(),
        rows: records.take(SHOWN_ROWS).collect(),
    })
}

/// The title as a name that every system takes for a file.
#[uniffi::export]
pub fn portable_name(title: &str) -> String {
    portable(title)
}

#[uniffi::export]
impl OpenVault {
    /// Makes notes of files that are outside of the vault, in `folder`. Nothing that is there
    /// changes: a name that is taken gets a number. Returns what became of each file, as JSON.
    pub fn import_files(&self, folder: &str, files: &str) -> Result<String, CoreError> {
        let folder = parse_folder(folder)?;
        let files: Vec<Wanted> = read(files)?;
        if !folder.is_root() && !self.vault.snapshot().contains(&folder) {
            self.vault.create_folder(&folder)?;
        }
        let made = files.iter().map(|file| {
            let made = self.import_file(&folder, file);
            made.unwrap_or_else(|CoreError::Failed { reason, .. }| Made {
                path: None,
                notes: 0,
                problem: Some(reason),
            })
        });
        json(&made.collect::<Vec<_>>())
    }

    /// Copies an Obsidian vault into the new folder `folder`. `uses_settings` also puts attachments and daily notes where Obsidian did. Returns what came
    /// as JSON, and nothing when `progress` was cancelled. What came until then stays.
    pub fn import_obsidian(
        &self,
        location: &str,
        folder: &str,
        uses_settings: bool,
        progress: Arc<ImportProgress>,
    ) -> Result<Option<String>, CoreError> {
        let folder = parse(folder)?;
        if folder.is_root() {
            return Err(refused("Choose a new folder for the vault."));
        }
        let source = Source::read_for(Path::new(location), self.vault.location());
        let source = source.map_err(failed)?;
        let notes = self.notes()?;
        if self.vault.snapshot().contains(&folder) {
            return Err(refused("There is a folder with this name already."));
        }
        let target = Target {
            vault: self.vault.clone(),
            index: notes,
            folder,
            record: Record::default(),
            progress: progress.0.clone(),
        };
        let (import, preferences) = obsidian::import(&source, &target).map_err(failed)?;
        match import.stopped {
            Some(ImportError::Cancelled) => return Ok(None),
            Some(error) => return Err(failed(error)),
            None => {}
        }
        let came = Came {
            notes: import.notes,
            attachments: import.attachments,
            preferences,
            findings: import.findings.map(|finding| finding.as_str()),
            left_out: import.left_out,
        };
        self.apply(came, uses_settings).map(Some)
    }

    /// Takes over the settings that Obsidian left in this vault itself.
    pub fn use_obsidian_settings(&self) -> Result<String, CoreError> {
        let source = Source::read(self.vault.location()).map_err(failed)?;
        let (preferences, findings) = source.preferences();
        let came = Came {
            notes: source.note_count(),
            attachments: source.attachment_count(),
            preferences,
            findings: findings.map(|finding| finding.text().as_str()),
            left_out: Vec::new(),
        };
        self.apply(came, true)
    }
}

impl OpenVault {
    fn import_file(&self, folder: &VaultPath, file: &Wanted) -> Result<Made, CoreError> {
        let location = Path::new(&file.path);
        let name = portable(&file.name);
        let free = |name: &str| {
            let path = folder.join(&FileName::parse(name).map_err(failed)?);
            Ok::<_, CoreError>(self.vault.snapshot().available_path(&path))
        };
        let made = |path: VaultPath, notes: usize| Made {
            path: Some(path.to_string()),
            notes,
            problem: None,
        };
        let text = match Kind::of(location) {
            Some(Kind::Csv) if file.is_database => {
                let path = free(&name)?;
                let files = csv_database(path.name(), &text_at(location)?)?;
                self.vault
                    .import_folder(&path, |target| {
                        for (path, text) in &files {
                            let location = target.join(path.as_str());
                            fs::write(&location, text)
                                .map_err(|error| ImportError::write(&location, error))?;
                        }
                        Ok::<_, ImportError>(())
                    })
                    .map_err(failed)?;
                return Ok(made(path, files.len() - 1));
            }
            Some(Kind::Csv) => csv_note(&name, &text_at(location)?),
            Some(Kind::Html) => match markdown_of(text_at(location)?.as_bytes()) {
                text if text.is_empty() => text,
                text => text + "\n",
            },
            Some(Kind::Pdf) => pdf_note(&name, &file.pages)?,
            None => return Err(refused("Only CSV, HTML and PDF files can be imported.")),
        };
        let path = free(&format!("{name}.md"))?;
        self.vault.create(&path, text)?;
        Ok(made(path, 1))
    }

    fn apply(&self, came_along: Came, uses_settings: bool) -> Result<String, CoreError> {
        let Preferences {
            attachments,
            daily_notes,
            templates,
            bookmarks,
            properties,
            excluded,
            ..
        } = came_along.preferences;
        let daily = daily_notes.as_ref().and_then(|it| it.template.clone());
        let mut left_out = came_along.left_out.into_iter().map(Missing::from).collect();
        let added = add_templates(self.vault.clone(), templates, daily);
        let (templates, daily_template) =
            came("Templates", added.map_err(failed), &mut left_out).unwrap_or_default();
        let marked = bookmarks.iter().try_for_each(|path| {
            Bookmarks::set(&self.vault, path, true)
                .map(drop)
                .map_err(failed)
        });
        let bookmarks = came("Bookmarks", marked, &mut left_out).map_or(0, |()| bookmarks.len());
        let added = match properties.is_empty() {
            true => Ok(0),
            false => self.edit_schema(|schema, types, factory| {
                add_properties(&properties, schema, types, factory)
            }),
        };
        let properties = came("Properties", added, &mut left_out).unwrap_or_default();
        let (mut attachments, mut daily_notes) = match uses_settings {
            true => (attachments, daily_notes),
            false => (None, None),
        };
        if attachments.is_some() || daily_notes.is_some() {
            let change = |settings: &mut VaultSettings| {
                if let Some(attachments) = &attachments {
                    attachments.apply_to(settings);
                }
                if let Some(daily_notes) = &daily_notes {
                    daily_notes.apply_to(settings, daily_template.as_deref());
                }
            };
            let changed = VaultSettings::update(&self.vault, change).map_err(failed);
            if came("Settings", changed, &mut left_out).is_none() {
                (attachments, daily_notes) = (None, None);
            }
        }
        let findings = came_along.findings.iter();
        let findings = findings.map(|(finding, count, examples)| Found {
            text: finding,
            count,
            examples: examples.join(", "),
        });
        let mut findings: Vec<_> = findings.collect();
        if !excluded.is_empty() {
            findings.push(Found {
                text: "Files that Obsidian excluded are not excluded here",
                count: excluded.len(),
                examples: excluded.join(", "),
            });
        }
        json(&Outcome {
            notes: came_along.notes,
            attachments: came_along.attachments,
            applied: Applied {
                templates,
                bookmarks,
                properties,
                attachments: attachments.map(|attachments| match attachments {
                    Attachments::NextToNote => "note".to_owned(),
                    Attachments::Folder(folder) => format!("/{folder}"),
                }),
                daily_notes: daily_notes.map(|daily| daily.folder.to_string()),
            },
            findings,
            left_out,
        })
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::{Value as Json, json};
    use tempfile::TempDir;

    use super::*;

    fn folder(files: &[(&str, &str)]) -> TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let location = folder.path().join(path);
            fs::create_dir_all(location.parent().unwrap()).unwrap();
            fs::write(location, text).unwrap();
        }
        folder
    }

    fn open(folder: &TempDir) -> OpenVault {
        OpenVault::new(folder.path().to_str().unwrap()).unwrap()
    }

    fn parsed(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    fn read_in(folder: &TempDir, path: &str) -> String {
        fs::read_to_string(folder.path().join(path)).unwrap()
    }

    #[test]
    fn files_become_notes_and_take_the_place_of_none() {
        let theirs = folder(&[
            (
                "People.csv",
                "Name,Team\nAna,\"Red | Blue\"\nAna,Green\n,\n",
            ),
            ("Page.html", "<h1>Hello</h1><p>World</p>"),
            ("Broken.txt", ""),
        ]);
        let mine = folder(&[("In/Page.md", "mine")]);
        let vault = open(&mine);
        let at = |name: &str| theirs.path().join(name);
        let files = json!([
            {"path": at("People.csv"), "name": "People"},
            {"path": at("People.csv"), "name": "People", "isDatabase": true},
            {"path": at("Page.html"), "name": "Page"},
            {"path": at("Scan.pdf"), "name": "Scan", "pages": ["One  \n\n\nTwo", " ", "Three"]},
            {"path": at("Empty.pdf"), "name": "Empty", "pages": [""]},
            {"path": at("Broken.txt"), "name": "Broken"},
        ]);
        let made = parsed(&vault.import_files("In", &files.to_string()).unwrap());
        let paths = made.as_array().unwrap().iter();
        let paths: Vec<_> = paths.map(|made| made["path"].as_str()).collect();
        let expected = [
            Some("In/People.md"),
            Some("In/People"),
            Some("In/Page 2.md"),
            Some("In/Scan.md"),
            None,
            None,
        ];
        assert_eq!(paths, expected);
        assert_eq!(made[1]["notes"], 3);
        assert_eq!(read_in(&mine, "In/Page.md"), "mine");
        let page = json!([{"path": at("Page.html"), "name": "Page"}]).to_string();
        let made = parsed(&vault.import_files("", &page).unwrap());
        assert_eq!(made[0]["path"], "Page.md");
        assert_eq!(read_in(&mine, "In/Page 2.md"), "# Hello\n\nWorld\n");
        assert_eq!(
            read_in(&mine, "In/Scan.md"),
            "# Scan\n\n## Page 1\n\nOne\n\nTwo\n\n---\n\n## Page 3\n\nThree\n"
        );
        let table = "# People\n\n| Name | Team |\n| --- | --- |\n| Ana | Red \\| Blue |\n\
                     | Ana | Green |\n|  |  |\n";
        assert_eq!(read_in(&mine, "In/People.md"), table);
        assert_eq!(
            read_in(&mine, "In/People/Ana 2.md"),
            "---\nTeam: Green\n---\n# Ana\n"
        );
        let databases = parsed(&vault.databases().unwrap());
        assert_eq!(databases[0]["folder"], "In/People");
    }

    #[test]
    fn an_obsidian_vault_brings_its_settings_and_a_stopped_import_leaves_nothing() {
        let theirs = folder(&[
            (".obsidian/app.json", r#"{"attachmentFolderPath": "Files"}"#),
            (".obsidian/templates.json", r#"{"folder": "Templates"}"#),
            (".obsidian/daily-notes.json", r#"{"folder": "Days"}"#),
            (
                ".obsidian/bookmarks.json",
                r#"{"items": [{"type": "file", "path": "Home.md"}]}"#,
            ),
            (".obsidian/types.json", r#"{"types": {"effort": "number"}}"#),
            ("Home.md", "[[Plan]]"),
            ("Plan.md", ""),
            ("Files/sea.png", ""),
            ("Templates/Meeting.md", "# {{title}}"),
        ]);
        let mine = folder(&[("Plan.md", "mine")]);
        let vault = open(&mine);
        let location = theirs.path().to_str().unwrap();

        let found = parsed(&inspect_import_folder(location).unwrap());
        assert_eq!(found["isObsidian"], true);
        assert_eq!(
            [&found["notes"], &found["attachments"], &found["bookmarks"]],
            [3, 1, 1]
        );

        let stopped = Arc::new(ImportProgress::new());
        stopped.cancel();
        let nothing = vault.import_obsidian(location, "Theirs", true, stopped);
        assert_eq!(nothing.unwrap(), None);
        assert!(!mine.path().join("Theirs").exists());

        let progress = Arc::new(ImportProgress::new());
        let came = vault.import_obsidian(location, "Theirs", true, progress.clone());
        let came = parsed(&came.unwrap().unwrap());
        assert_eq!(progress.done(), 4);
        assert_eq!(
            came["applied"],
            json!({
                "templates": 1, "bookmarks": 1, "properties": 1,
                "attachments": "/Theirs/Files", "dailyNotes": "Theirs/Days",
            })
        );
        assert_eq!(read_in(&mine, "Theirs/Home.md"), "[[Theirs/Plan]]");
        let settings = parsed(&vault.settings().unwrap());
        assert_eq!(settings["dailyNotes"]["folder"], "Theirs/Days");
        assert_eq!(settings["editor"]["imageStorageCustomPath"], "Theirs/Files");
        let bookmarks = parsed(&vault.bookmarks().unwrap());
        assert_eq!(bookmarks[0]["path"], "Theirs/Home.md");

        let again = vault.import_obsidian(location, "Theirs", true, Arc::default());
        assert!(again.is_err());
    }

    #[test]
    fn settings_that_cannot_be_read_do_not_stop_the_notes() {
        let theirs = folder(&[
            (".obsidian/app.json", r#"{"attachmentFolderPath": "Files"}"#),
            (
                ".obsidian/bookmarks.json",
                r#"{"items": [{"type": "file", "path": "Home.md"}]}"#,
            ),
            ("Home.md", "text"),
            ("Files/sea.png", ""),
        ]);
        let mine = folder(&[(".pitaya/app.json", "{broken")]);
        let location = theirs.path().to_str().unwrap();
        let came = open(&mine).import_obsidian(location, "Theirs", true, Arc::default());
        let came = parsed(&came.unwrap().unwrap());
        assert_eq!(came["notes"], 1);
        assert_eq!(came["applied"]["bookmarks"], 1);
        assert_eq!(came["applied"]["attachments"], Json::Null);
        assert_eq!(came["leftOut"].as_array().unwrap().len(), 1);
        assert_eq!(came["leftOut"][0]["path"], "Settings");
        assert_eq!(read_in(&mine, "Theirs/Home.md"), "text");
        assert_eq!(read_in(&mine, ".pitaya/app.json"), "{broken");
    }

    #[test]
    fn an_exported_note_has_its_pictures_diagrams_and_its_first_table() {
        let mine = folder(&[("Work/Note.md", ""), ("Files/sea.svg", "<svg/>")]);
        fs::write(mine.path().join("Files/dot.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
        let vault = open(&mine);
        let text = "---\ntags: [a, b]\n---\n![[dot.png]]\n\n| A |\n| --- |\n| 1 |\n\n\
            ```mermaid\nflowchart TD\nA --> B\n```\n";
        let page = vault.export_html("Work/Note.md", text).unwrap();
        assert!(page.contains("data:image/png;base64,"), "{page}");
        assert!(page.contains("data:image/svg+xml;base64,"), "{page}");
        assert!(!page.contains("flowchart TD"), "{page}");
        let csv = vault.export_csv("Work/Note.md", text).unwrap();
        assert_eq!(csv, "\u{feff}A\r\n1\r\n");
        let (without, _) = text.split_once("\n\n").unwrap();
        let csv = vault.export_csv("Work/Note.md", without).unwrap();
        assert_eq!(csv, "\u{feff}title,tags\r\nNote,\"a, b\"\r\n");
    }
}
