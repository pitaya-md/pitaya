use std::{path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, AsyncWindowContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
    prelude::FluentBuilder,
};
use import::{ImportError, Progress};
use live_index::LiveIndex;
use obsidian::{Finding, Import, Source, import};
use settings_ui::{DialogHeader, Disclosure};
use ui::{
    Button, ButtonVariant, Label, ModalKind, Spinner, Switch, TextField, TextFieldEvent, Toast,
    ToastKind, Tone, rems_from_px,
};
use vault::{Vault, VaultPath};
use workspace::{OpenVault, Workspace};

use plugin_ui::PluginOffers;

use crate::parts::{
    self, buttons, count, folder_field, frame, heading, imported_title, labeled_folder,
    left_out_lines, muted, problem_line, source_title, story_part, tick, typed_folder,
};

use super::{
    plugins::{self, Added},
    settings::{Applied, ThemeSteps, apply, shares_settings},
};

const FAILURE: &str = "The Vault Was Not Imported";

/// Asks for the folder of an Obsidian vault and shows what to do with it.
pub(crate) fn choose_vault(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose Vault".into()),
    };
    let open = async move |chosen, this, mut cx| open(Some(chosen), &this, &mut cx).await;
    parts::choose(options, FAILURE, open, window, cx);
}

/// Does the same with the settings that Obsidian left in the open vault itself.
pub(crate) fn use_settings(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(window, async move |this, cx| open(None, &this, cx).await)
        .detach();
}

async fn open(
    other: Option<PathBuf>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) {
    let is_import = other.is_some();
    let vault = workspace.read_with(cx, |workspace, cx| {
        workspace.vault().read(cx).vault().clone()
    });
    let Ok(vault) = vault else {
        return;
    };
    let read = cx.background_spawn(async move {
        match other {
            Some(other) => Source::read_for(&other, vault.location()),
            None => Source::read(vault.location()),
        }
    });
    let read = read.await;
    workspace
        .update_in(cx, |workspace, window, cx| match read {
            Err(error) => workspace.report(FAILURE, &error, cx),
            Ok(source) if !is_import && !source.has_config() => {
                let text = "Obsidian left no settings in this vault";
                workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
            }
            Ok(source) => {
                let vault = workspace.vault().clone();
                let this = cx.weak_entity();
                let view =
                    cx.new(|cx| ObsidianDialog::new(source, is_import, vault, this, window, cx));
                workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
            }
        })
        .ok();
}

const TITLE: &str = "Import from Obsidian";

/// Asks how to import, shows how far that is, and then says what came along.
pub(crate) struct ObsidianDialog {
    source: Arc<Source>,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    /// Absent when only the settings of the open vault are used.
    folder: Option<Entity<TextField>>,
    replaces_settings: bool,
    shares_settings: bool,
    stage: Stage,
    /// Whether the dialog tells what it does with each kind of file, before and after.
    shows_details: bool,
    shows_differences: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

enum Stage {
    Options {
        problem: Option<String>,
    },
    Running {
        progress: Arc<Progress>,
        /// Present once the files are copied.
        themes: Option<Arc<ThemeSteps>>,
        _tick: Task<()>,
    },
    Done(Box<Outcome>),
}

struct Outcome {
    /// Absent when no files were copied.
    copied: Option<(VaultPath, usize, usize)>,
    applied: Applied,
    plugins: Added,
    findings: Vec<(String, String)>,
    left_out: Vec<String>,
}

impl ObsidianDialog {
    fn new(
        source: Source,
        is_import: bool,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let folder = is_import.then(|| {
            let folder = folder_field(&source.name(), &vault, window, cx);
            subscriptions.push(
                cx.subscribe_in(&folder, window, |this, _, event, window, cx| match event {
                    TextFieldEvent::Submitted => this.start(window, cx),
                    TextFieldEvent::Changed => {
                        this.stage = Stage::Options { problem: None };
                        cx.notify();
                    }
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                }),
            );
            folder
        });
        cx.on_release(|this, _| {
            if let Stage::Running { progress, .. } = &this.stage {
                progress.cancel();
            }
        })
        .detach();
        Self {
            replaces_settings: false,
            shares_settings: shares_settings(&vault, cx),
            source: Arc::new(source),
            vault,
            workspace,
            folder,
            stage: Stage::Options { problem: None },
            shows_details: false,
            shows_differences: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The folder that the user typed, or what is wrong with it.
    fn target(&self, cx: &Context<Self>) -> Result<Option<VaultPath>, String> {
        let folder = self.folder.as_ref();
        folder
            .map(|folder| typed_folder(folder, &self.vault, cx))
            .transpose()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Options { .. }) {
            return;
        }
        let target = match self.target(cx) {
            Ok(target) => target,
            Err(problem) => return self.show_options(Some(problem), cx),
        };
        let progress = Arc::new(Progress::default());
        self.stage = Stage::Running {
            progress: progress.clone(),
            themes: None,
            _tick: tick(cx),
        };
        window.focus(&self.focus, cx);
        cx.notify();

        let (source, vault) = (self.source.clone(), self.vault.clone());
        let read = source.clone();
        let (workspace, replaces_settings) = (self.workspace.clone(), self.replaces_settings);
        // It goes on when the dialog closes, so that files which are in the vault already get the
        // settings that belong to them.
        cx.spawn_in(window, async move |this, cx| {
            let copied = copy(source, target.clone(), &vault, progress, cx).await;
            let import = match copied {
                Ok(import) => import,
                Err(error) => {
                    let is_cancelled = matches!(error.downcast_ref(), Some(ImportError::Cancelled));
                    let problem = (!is_cancelled).then(|| format!("{error:#}"));
                    let shown = this.update(cx, |this, cx| this.show_options(problem.clone(), cx));
                    if let (Err(_), Some(problem)) = (shown, problem) {
                        workspace
                            .update(cx, |workspace, cx| workspace.report(FAILURE, &problem, cx))
                            .ok();
                    }
                    return;
                }
            };
            let preferences = import.preferences.clone();
            let read = cx.background_spawn(async move { (read.themes(), read.plugins()) });
            let (themes, plugins) = read.await;
            let steps = Arc::new(ThemeSteps::new(&themes));
            this.update(cx, |this, cx| {
                if let Stage::Running { themes, .. } = &mut this.stage {
                    *themes = Some(steps.clone());
                    cx.notify();
                }
            })
            .ok();
            let applied = apply(
                preferences,
                themes,
                steps,
                replaces_settings,
                vault.clone(),
                cx,
            )
            .await;
            let plugins = plugins::add(plugins, target.is_some(), &vault, cx).await;
            let outcome = Outcome::new(target, import, applied, plugins);
            let title = outcome.title();
            let shown = this.update(cx, |this, cx| {
                if let Some(offers) = &outcome.plugins.offers {
                    cx.observe(offers, |_, _, cx| cx.notify()).detach();
                }
                this.stage = Stage::Done(Box::new(outcome));
                cx.notify();
            });
            if shown.is_err() {
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.show_toast(Toast::new(ToastKind::Success, title), cx);
                    })
                    .ok();
            }
        })
        .detach();
    }

    fn show_options(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        self.stage = Stage::Options { problem };
        cx.notify();
    }

    fn options(&self, problem: Option<&str>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let source = &self.source;
        let look = match (source.has_config(), self.shares_settings) {
            (false, _) => "",
            (true, true) => "Themes from Obsidian come to this vault, to choose from.",
            (true, false) => {
                "Themes from Obsidian come to this vault, which takes the look it had there. What \
                 was already chosen on the Appearance page stays."
            }
        };
        let plugins = match source.has_config() {
            true => "Plugins stay off until you turn them on.",
            false => "",
        };
        let text = match &self.folder {
            Some(_) => format!("The original stays as it is. {look} {plugins}"),
            None => format!(
                "{look} Templates, bookmarks and types of properties are added too. {plugins} \
                 The notes stay as they are."
            ),
        };
        let change = self.folder.is_some().then(|| {
            Button::new("change", "Change…")
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.emit(DismissEvent);
                    this.workspace
                        .update(cx, |workspace, cx| choose_vault(workspace, window, cx))
                        .ok();
                }))
        });
        let without_settings = "Obsidian has no settings in this folder, so only the files come.";
        let start = match &self.folder {
            Some(_) => "Import",
            None => "Use Settings",
        };
        let this = cx.weak_entity();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(source_title(
                source.name(),
                source.note_count(),
                source.attachment_count(),
                change,
            ))
            .children(self.folder.as_ref().map(labeled_folder))
            .child(if source.has_config() {
                let label = "Put attachments and daily notes where Obsidian did";
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(rems_from_px(12.))
                    .child(Label::new(label))
                    .child(
                        div().debug_selector(|| "obsidian.settings".into()).child(
                            Switch::new("settings", label, self.replaces_settings)
                                .hide_label()
                                .on_toggle(move |is_on, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.replaces_settings = is_on;
                                        cx.notify();
                                    })
                                    .ok();
                                }),
                        ),
                    )
                    .into_any_element()
            } else {
                Label::new(without_settings)
                    .tone(Tone::Muted)
                    .into_any_element()
            })
            .child(
                self.details("What comes along", cx)
                    .child(muted(text.trim().to_owned(), cx)),
            )
            .children(problem.map(|problem| problem_line(problem, cx)))
            .child(
                buttons()
                    .child(
                        Button::new("cancel", "Cancel")
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        div().debug_selector(|| "obsidian.start".into()).child(
                            Button::new("start", start).on_click(
                                cx.listener(|this, _, window, cx| this.start(window, cx)),
                            ),
                        ),
                    ),
            )
    }

    fn details(&self, label: &'static str, cx: &Context<Self>) -> Disclosure {
        let this = cx.weak_entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.shows_details = !this.shows_details;
                cx.notify();
            })
            .ok();
        };
        Disclosure::new("details", label, self.shows_details, toggle)
    }

    fn differences(&self, cx: &Context<Self>) -> Disclosure {
        let this = cx.weak_entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.shows_differences = !this.shows_differences;
                cx.notify();
            })
            .ok();
        };
        let label = "What is different here";
        Disclosure::new("differences", label, self.shows_differences, toggle)
    }

    fn running(&self, progress: &Arc<Progress>) -> impl IntoElement + use<> {
        let count = self.source.note_count() + self.source.attachment_count();
        let text = match self.folder {
            Some(_) => format!("{} of {count} files", progress.done()),
            None => "Reading the settings…".to_owned(),
        };
        parts::running(progress, count, text)
    }
}

/// The files are in the vault by now, so there is nothing to cancel.
fn converting(steps: &ThemeSteps, cx: &Context<ObsidianDialog>) -> impl IntoElement + use<> {
    let text = steps.text();
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(8.))
                .child(Spinner::new("converting", text.clone()))
                .child(Label::new(text)),
        )
        .child(muted(
            "A theme with many options can take half a minute. The import goes on when you close \
             this window."
                .to_owned(),
            cx,
        ))
        .child(
            buttons().child(
                Button::new("close", "Close")
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
            ),
        )
}

/// Copies the files into `target`, or only reads the settings without one.
async fn copy(
    source: Arc<Source>,
    target: Option<VaultPath>,
    vault: &Entity<OpenVault>,
    progress: Arc<Progress>,
    cx: &mut AsyncWindowContext,
) -> Result<Import> {
    let Some(target) = target else {
        let read = cx.background_spawn(async move {
            let (preferences, findings) = source.preferences();
            Import {
                notes: 0,
                attachments: 0,
                preferences,
                findings,
                left_out: Vec::new(),
            }
        });
        return Ok(read.await);
    };
    let (files, settled) = cx.update(|_, cx| {
        let files: Vault = vault.read(cx).vault().clone();
        let index = LiveIndex::of(vault, cx);
        (files, index.update(cx, |index, _| index.settled()))
    })?;
    let index = settled
        .await
        .context("The notes of this vault are not read")?;
    let copied =
        cx.background_spawn(async move { import(&source, &files, &index, &target, &progress) });
    Ok(copied.await?)
}

impl Outcome {
    fn new(target: Option<VaultPath>, import: Import, applied: Applied, plugins: Added) -> Self {
        let findings = import.findings.iter();
        let findings = findings.map(|(finding, count, examples)| {
            (
                format!("{} ({count})", describe(finding)),
                examples.join(", "),
            )
        });
        let mut findings: Vec<_> = findings.collect();
        if !plugins.kept.is_empty() {
            let line = "Plugins that this vault had already stay as they were";
            findings.push((line.to_owned(), plugins.kept.join(", ")));
        }
        if plugins.count > 0 && target.is_some() {
            let line = "Settings of plugins that name a folder still name the old one";
            findings.push((line.to_owned(), String::new()));
        }
        let excluded = &import.preferences.excluded;
        if !excluded.is_empty() {
            let line = "Files that Obsidian excluded are not excluded here. To take them out of the \
                        search and of the file list too, add these to Excluded files on the \
                        General page";
            findings.push((line.to_owned(), excluded.join(", ")));
        }
        Self {
            copied: target.map(|target| (target, import.notes, import.attachments)),
            findings,
            applied,
            plugins,
            left_out: left_out_lines(&import.left_out),
        }
    }

    fn title(&self) -> String {
        match &self.copied {
            Some((folder, notes, others)) => imported_title(folder, *notes, *others),
            None => "The settings of Obsidian are in use".to_owned(),
        }
    }

    fn view(
        &self,
        dialog: &ObsidianDialog,
        cx: &Context<ObsidianDialog>,
    ) -> impl IntoElement + use<> {
        let applied = &self.applied;
        let mut came: Vec<String> = [
            (applied.themes, "theme"),
            (self.plugins.count, "plugin"),
            (applied.templates, "template"),
            (applied.bookmarks, "bookmark"),
            (applied.properties, "property type"),
        ]
        .into_iter()
        .filter(|(number, _)| *number > 0)
        .map(|(number, name)| count(number, name))
        .collect();
        if applied.has_look {
            came.push("the look".to_owned());
        }
        if applied.has_settings {
            came.push("the places for attachments and daily notes".to_owned());
        }
        let mut problems = applied.problems.clone();
        problems.extend_from_slice(&self.plugins.problems);
        let offers = self.plugins.offers.clone();
        let is_open = offers
            .as_ref()
            .is_some_and(|offers| offers.read(cx).is_open());
        let turn_on = offers.clone().filter(|_| is_open).map(|offers| {
            let chosen = offers.read(cx).chosen_count(cx);
            let label = format!("Turn On {}", count(chosen, "Plugin"));
            div().debug_selector(|| "obsidian.turn-on".into()).child(
                Button::new("turn-on", label)
                    .disabled(chosen == 0)
                    .on_click(move |_, _, cx| offers.update(cx, PluginOffers::turn_on)),
            )
        });
        let plain = |lines: &[String]| -> Vec<_> {
            lines.iter().map(|line| (line.clone(), None)).collect()
        };
        let findings = self.findings.iter();
        let findings = findings.map(|(line, examples)| (line.clone(), Some(examples.clone())));
        let story = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .child(heading(self.title()))
            .children(story_part("Did not come along", plain(&self.left_out), cx))
            .children(story_part("Not added", plain(&problems), cx))
            .when(!came.is_empty(), |story| {
                let text = format!("Also taken over: {}.", came.join(", "));
                story.child(dialog.details("See what came", cx).child(muted(text, cx)))
            })
            .when(!self.findings.is_empty(), |story| {
                story.child(dialog.differences(cx).children(story_part(
                    "Different here",
                    findings,
                    cx,
                )))
            })
            .children(offers.map(|offers| {
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(6.))
                    .child(
                        Label::new("Plugins that were on in Obsidian").weight(FontWeight::MEDIUM),
                    )
                    .child(offers)
            }));
        div()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .debug_selector(|| "obsidian.done".into())
            .child(div().id("story").min_h_0().overflow_y_scroll().child(story))
            .child(
                buttons()
                    .flex_none()
                    .child(
                        Button::new("done", if is_open { "Leave Them Off" } else { "Done" })
                            .when(is_open, |it| it.variant(ButtonVariant::Secondary))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .children(turn_on),
            )
    }
}

fn describe(finding: Finding) -> &'static str {
    match finding {
        Finding::CssSnippet => "CSS snippets do not come along",
        Finding::Dataview => "Dataview queries need the Dataview plugin",
        Finding::DataviewFolder => {
            "Dataview queries that name a folder find nothing, because it is inside another one now"
        }
        Finding::Templater => "Templater commands stay as text",
        Finding::Canvas => "Canvas files cannot be opened yet",
        Finding::Excalidraw => "Excalidraw drawings come along unchanged",
        Finding::Link => "Links that could not be kept right",
        Finding::Bookmark => "Only notes can have a bookmark",
        Finding::PropertyType => "Types of properties without a counterpart",
        Finding::DateFormat => "Date formats without a counterpart",
        Finding::Hotkey => "Keyboard shortcuts do not come along",
        Finding::ExcludedByExpression => {
            "Files excluded with a regular expression are not excluded here"
        }
        Finding::AttachmentFolder => "Attachment folders next to each note are not supported",
    }
}

impl EventEmitter<DismissEvent> for ObsidianDialog {}

impl Focusable for ObsidianDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match (&self.folder, &self.stage) {
            (Some(folder), Stage::Options { .. }) => folder.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl Render for ObsidianDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match (&self.folder, &self.stage) {
            (Some(_), Stage::Running { themes: None, .. }) => {
                format!("Bringing {}", self.source.name())
            }
            (Some(_), _) => TITLE.to_owned(),
            (None, _) => "Use Obsidian Settings".to_owned(),
        };
        let content = match &self.stage {
            Stage::Options { problem } => self.options(problem.as_deref(), cx).into_any_element(),
            Stage::Running {
                themes: Some(steps),
                ..
            } => converting(steps, cx).into_any_element(),
            Stage::Running { progress, .. } => self.running(progress).into_any_element(),
            Stage::Done(outcome) => outcome.view(self, cx).into_any_element(),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(title, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, content)
    }
}
