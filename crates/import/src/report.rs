use language::{Text, tr};
use vault::VaultPath;

use crate::{Import, ImportError, Target};

impl Import {
    /// Writes a note that says what did not come and what is different, when there is anything to
    /// say about what came. `details` is what else there is to tell, in Markdown.
    pub fn report(&mut self, app: &str, details: &str, target: &Target) {
        let is_over = self.stopped.is_none() && self.missing.is_empty();
        let has_news = self.notes + self.attachments > 0;
        let has_differences = self.came_back > 0
            || !self.left_out.is_empty()
            || !self.findings.is_empty()
            || !details.is_empty();
        if !has_news || (is_over && !has_differences) {
            return;
        }
        let report = target
            .folder
            .resolve(&format!("{}.md", tr!("{app} import")));
        let report = report.map(|path| target.vault.snapshot().available_path(&path));
        let text = self.text(app, details);
        let written = report
            .map_err(|error| error.to_string())
            .and_then(|path: VaultPath| {
                let written = target.vault.create(&path, text);
                written.map_err(|error| error.to_string())
            });
        match written {
            Ok(saved) => self.report = Some(saved.path),
            Err(error) => log::error!("the report of an import could not be written: {error}"),
        }
    }

    fn text(&self, app: &str, details: &str) -> String {
        let notes = {
            let count = self.notes;
            tr!(count, one: "{count} note", other: "{count} notes")
        };
        let others = {
            let count = self.attachments;
            tr!(count, one: "{count} other file",
            other: "{count} other files")
        };
        let mut text = tr!("What came from {app}: {notes} and {others}.") + "\n";
        let mut add = |line: &str| text.extend(["\n", line, "\n"]);
        if self.here > 0 {
            add(&{
                let count = self.here;
                tr!(count, one: "{count} file came before and stayed as it is here.",
                other: "{count} files came before and stayed as they are here.")
            });
        }
        if self.came_back > 0 {
            add(&{
                let count = self.came_back;
                tr!(count, one: "{count} file came before, had been deleted or moved outside of \
                                 Pitaya, and came again.",
                other: "{count} files came before, had been deleted or moved outside of Pitaya, \
                        and came again.")
            });
        }
        match &self.stopped {
            None => {}
            Some(ImportError::Cancelled) => {
                add(tr!("The import was cancelled before the end.").as_str());
            }
            Some(error) => add(&tr!(
                "The import stopped before the end: {error}.",
                error = quoted(&error.to_string())
            )),
        }
        let missing = self.missing.iter().map(|path| quoted(path));
        let about =
            tr!("Import again to bring these. What is here already does not come twice.").as_str();
        add_part(&mut text, tr!("Still missing"), about, missing);
        let left_out = self.left_out.iter();
        let left_out =
            left_out.map(|file| format!("{}: {}", quoted(&file.path), plain(&file.reason)));
        add_part(&mut text, tr!("Did not come along"), "", left_out);
        let findings = self.findings.iter().map(|(finding, count, examples)| {
            let examples: Vec<_> = examples.iter().map(|example| quoted(example)).collect();
            match examples.is_empty() {
                true => format!("{finding} ({count})"),
                false => format!("{finding} ({count}): {}", examples.join(", ")),
            }
        });
        add_part(&mut text, tr!("Different here"), "", findings);
        if !details.is_empty() {
            text.push('\n');
            text.push_str(details);
        }
        text
    }
}

fn add_part(text: &mut String, title: Text, about: &str, lines: impl IntoIterator<Item = String>) {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_none() {
        return;
    }
    text.push_str(&format!("\n## {title}\n\n"));
    if !about.is_empty() {
        text.push_str(&format!("{about}\n\n"));
    }
    for line in lines {
        text.push_str(&format!("- {line}\n"));
    }
}

/// A name of the other app, without links and tags that it would make in a note.
fn quoted(text: &str) -> String {
    format!("`{}`", text.replace('`', "'").replace(['\n', '\r'], " "))
}

/// A reason can have the words of the system.
fn plain(reason: &impl ToString) -> String {
    reason.to_string().replace(['\n', '\r'], " ")
}
