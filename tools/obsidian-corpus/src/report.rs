use std::{collections::BTreeMap, fmt::Write as _};

use plugin_host::{Failure, PluginError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Load,
    Enable,
    Settings,
    Views,
    Commands,
    Sections,
    Disable,
    Check,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub enum Outcome {
    Passed,
    /// The plugin registered no settings tab.
    Absent,
    Failed {
        error: String,
        missing_api: Option<String>,
        at: Option<String>,
    },
    /// An earlier stage failed.
    Skipped,
}

/// The innermost stack frame in the plugin's own bundle.
fn plugin_frame(failure: &Failure) -> Option<String> {
    let stack = failure.stack.as_deref()?;
    let frame = stack.lines().find(|line| line.contains("plugin:"))?;
    Some(frame.trim().to_owned())
}

impl Outcome {
    pub fn failed(error: &PluginError) -> Self {
        match error {
            PluginError::Thrown(failure) => Self::Failed {
                error: format!("{}: {}", failure.name, failure.message),
                missing_api: failure.missing_api.clone(),
                at: plugin_frame(failure),
            },
            PluginError::Stopped(reason) => Self::Failed {
                error: format!("stopped: {reason}"),
                missing_api: None,
                at: None,
            },
            PluginError::Denied(error) => Self::Failed {
                error: error.to_string(),
                missing_api: None,
                at: None,
            },
        }
    }

    fn passed(&self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// An exception that no stage was waiting for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AsyncFailure {
    pub during: Stage,
    pub error: String,
    pub missing_api: Option<String>,
    pub at: Option<String>,
}

impl AsyncFailure {
    pub fn new(during: Stage, failure: &Failure) -> Self {
        Self {
            during,
            error: format!("{}: {}", failure.name, failure.message),
            missing_api: failure.missing_api.clone(),
            at: plugin_frame(failure),
        }
    }
}

/// One command that ran or one view that opened.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Use {
    pub name: String,
    pub error: Option<String>,
}

impl Use {
    pub fn new(name: String, result: Result<(), String>) -> Self {
        Self {
            name,
            error: result.err(),
        }
    }
}

/// Whether the plugin did its job on notes that need it, with the result that a user expects.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckResult {
    pub expects: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginReport {
    pub id: String,
    pub version: String,
    pub bundle_kb: usize,
    pub load: Outcome,
    pub enable: Outcome,
    pub settings: Outcome,
    pub views: Vec<Use>,
    pub commands: Vec<Use>,
    /// Sections of notes that went through the plugin's processors.
    pub sections: Vec<Use>,
    pub changed_sections: usize,
    /// Blocks of a note without anything for plugins that the plugin changed anyway.
    pub changed_plain_blocks: Vec<String>,
    pub disable: Outcome,
    /// Absent when nobody wrote down what the plugin should do.
    pub check: Option<CheckResult>,
    pub load_ms: u128,
    pub enable_ms: u128,
    pub dom_nodes: usize,
    pub missing: Vec<String>,
    pub async_failures: Vec<AsyncFailure>,
    /// What the plugin wrote with `console.error`, often an error that it caught.
    pub logged_errors: Vec<String>,
}

impl PluginReport {
    pub fn new(id: &str, version: &str, bundle_kb: usize) -> Self {
        Self {
            id: id.to_owned(),
            version: version.to_owned(),
            bundle_kb,
            load: Outcome::Skipped,
            enable: Outcome::Skipped,
            settings: Outcome::Skipped,
            views: Vec::new(),
            commands: Vec::new(),
            sections: Vec::new(),
            changed_sections: 0,
            changed_plain_blocks: Vec::new(),
            disable: Outcome::Skipped,
            check: None,
            load_ms: 0,
            enable_ms: 0,
            dom_nodes: 0,
            missing: Vec::new(),
            async_failures: Vec::new(),
            logged_errors: Vec::new(),
        }
    }

    pub fn crashed(id: &str, version: &str, bundle_kb: usize, error: String) -> Self {
        Self {
            load: Outcome::Failed {
                error,
                missing_api: None,
                at: None,
            },
            ..Self::new(id, version, bundle_kb)
        }
    }

    fn stages(&self) -> [(Stage, &Outcome); 4] {
        [
            (Stage::Load, &self.load),
            (Stage::Enable, &self.enable),
            (Stage::Settings, &self.settings),
            (Stage::Disable, &self.disable),
        ]
    }

    /// The stage that failed first, with its error and the API that was missing.
    fn blocked_by(&self) -> Option<(Stage, &str, Option<&str>)> {
        self.stages()
            .into_iter()
            .find_map(|(stage, outcome)| match outcome {
                Outcome::Failed {
                    error, missing_api, ..
                } => Some((stage, error.as_str(), missing_api.as_deref())),
                _ => None,
            })
    }

    /// Every lifecycle stage passed. It says nothing about what the plugin is for.
    fn started(&self) -> bool {
        self.blocked_by().is_none()
    }

    /// Every view opened and every command ran, and nothing failed later or was logged as an error.
    fn ran_without_error(&self) -> bool {
        self.started()
            && self.uses().all(|it| it.error.is_none())
            && self.async_failures.is_empty()
            && self.logged_errors.is_empty()
    }

    fn uses(&self) -> impl Iterator<Item = &Use> {
        self.views
            .iter()
            .chain(&self.commands)
            .chain(&self.sections)
    }

    fn works(&self) -> bool {
        self.check.as_ref().is_some_and(|it| it.error.is_none())
    }

    fn misses_nothing(&self) -> bool {
        self.started() && self.missing.is_empty()
    }
}

pub struct Summary<'a>(pub &'a [PluginReport]);

impl Summary<'_> {
    fn count(&self, test: impl Fn(&PluginReport) -> bool) -> usize {
        self.0.iter().filter(|report| test(report)).count()
    }

    pub fn render(&self) -> String {
        let mut text = String::new();
        for report in self.0 {
            let mark = |outcome: &Outcome| match outcome {
                Outcome::Passed => "yes",
                Outcome::Absent => "none",
                Outcome::Failed { .. } => "FAIL",
                Outcome::Skipped => "-",
            };
            let _ = writeln!(
                text,
                "{:<36} load {:<5} enable {:<5} settings {:<5} disable {:<5} {:>5} ms  {}",
                report.id,
                mark(&report.load),
                mark(&report.enable),
                mark(&report.settings),
                mark(&report.disable),
                report.load_ms + report.enable_ms,
                report
                    .blocked_by()
                    .map_or_else(String::new, |(stage, error, api)| format!(
                        "{stage:?}: {}",
                        api.map_or_else(|| shorten(error), ToOwned::to_owned)
                    )),
            );
        }
        let total = self.0.len();
        let views: Vec<_> = self.0.iter().flat_map(|report| &report.views).collect();
        let commands: Vec<_> = self.0.iter().flat_map(|report| &report.commands).collect();
        let sections: Vec<_> = self.0.iter().flat_map(|report| &report.sections).collect();
        let checked = self.count(|it| it.check.is_some());
        let without_error = |uses: &[&Use]| uses.iter().filter(|it| it.error.is_none()).count();
        let rows = [
            ("loaded", self.count(|it| it.load.passed()), total),
            ("enabled", self.count(|it| it.enable.passed()), total),
            (
                "settings opened, or none",
                self.count(|it| matches!(it.settings, Outcome::Passed | Outcome::Absent)),
                total,
            ),
            ("disabled", self.count(|it| it.disable.passed()), total),
            ("views opened", without_error(&views), views.len()),
            ("commands ran", without_error(&commands), commands.len()),
            (
                "sections processed",
                without_error(&sections),
                sections.len(),
            ),
            ("STARTED", self.count(PluginReport::started), total),
            (
                "ran without any error",
                self.count(PluginReport::ran_without_error),
                total,
            ),
            (
                "WORKS (functional check)",
                self.count(PluginReport::works),
                checked,
            ),
            (
                "NOTHING MISSING",
                self.count(PluginReport::misses_nothing),
                total,
            ),
        ];
        let _ = writeln!(text);
        for (name, count, total) in rows {
            let _ = writeln!(text, "{name:<32} {count:>4} / {total}");
        }
        let _ = writeln!(text, "\nPlain notes that a plugin changes");
        for report in self.0 {
            if !report.changed_plain_blocks.is_empty() {
                let blocks = report.changed_plain_blocks.join(", ");
                let _ = writeln!(text, "  {:<32} {blocks}", report.id);
            }
        }
        let _ = writeln!(text, "\nFunctional checks");
        for report in self.0 {
            if let Some(check) = &report.check {
                let _ = writeln!(
                    text,
                    "  {:<32} {}  {}",
                    report.id,
                    if check.error.is_none() {
                        "works"
                    } else {
                        "FAILS"
                    },
                    check
                        .error
                        .as_deref()
                        .map_or(check.expects.clone(), shorten),
                );
            }
        }
        self.rank(&mut text, "blocks a stage", |report| {
            report
                .blocked_by()
                .map(|(_, error, api)| {
                    api.map_or_else(|| format!("error: {}", shorten(error)), ToOwned::to_owned)
                })
                .into_iter()
                .collect()
        });
        self.rank(&mut text, "raises an async failure", |report| {
            let mut names: Vec<_> = report
                .async_failures
                .iter()
                .map(|failure| {
                    failure
                        .missing_api
                        .clone()
                        .unwrap_or_else(|| format!("error: {}", shorten(&failure.error)))
                })
                .collect();
            names.sort();
            names.dedup();
            names
        });
        self.rank(
            &mut text,
            "makes a view, a command or a section fail",
            |report| {
                let errors = report.uses().filter_map(|it| it.error.as_deref());
                let mut names: Vec<_> = errors.map(shorten).collect();
                names.sort();
                names.dedup();
                names
            },
        );
        self.rank(&mut text, "is touched", |report| {
            let mut names = report.missing.clone();
            names.sort();
            names.dedup();
            names
        });
        text
    }

    fn rank(&self, text: &mut String, title: &str, names: impl Fn(&PluginReport) -> Vec<String>) {
        let mut plugins: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for report in self.0 {
            for name in names(report) {
                plugins.entry(name).or_default().push(&report.id);
            }
        }
        let mut ranked: Vec<_> = plugins.into_iter().collect();
        ranked.sort_by_key(|(_, plugins)| std::cmp::Reverse(plugins.len()));
        let _ = writeln!(text, "\nWhat {title}, by plugins ({})", ranked.len());
        for (name, plugins) in ranked.iter().take(60) {
            let _ = writeln!(
                text,
                "{:>4}  {name}  [{}]",
                plugins.len(),
                plugins[..plugins.len().min(3)].join(", ")
            );
        }
    }
}

fn shorten(error: &str) -> String {
    let line = error.lines().next().unwrap_or_default();
    line.chars().take(140).collect()
}
