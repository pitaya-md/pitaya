use language::{Text, tr};
use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use gpui::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    Render, Styled, Subscription, WeakEntity, Window, div,
};
use import::{Import, Progress};
use obsidian::{Finding, Source, import};
use settings_ui::{DialogHeader, Disclosure};
use ui::{
    Button, ButtonVariant, Label, ModalKind, Switch, TextField, TextFieldEvent, Toast, ToastKind,
    Tone, dialog_buttons, rems_from_px,
};
use vault::VaultPath;
use workspace::{OpenVault, Workspace};

use crate::{
    apps::OtherApp,
    job::{Job, Origin, Phase},
    outcome::Outcome,
    parts::{
        self, folder_field, frame, labeled_folder, muted, problem_line, source_title, typed_folder,
    },
};

use super::{
    plugins::{self, Added},
    settings::{Applied, ThemeSteps, apply, shares_settings},
};

const FAILURE: Text = tr!("The Vault Was Not Imported");

/// Asks for the folder of an Obsidian vault and shows what to do with it.
pub(crate) fn choose_vault(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let options = PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("Choose Vault").into()),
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
    let open = workspace.read_with(cx, |workspace, _| workspace.vault().downgrade());
    let earlier = match (&read, open) {
        (Ok(source), Ok(vault)) if is_import => origin(source).earlier_folder(&vault, cx).await,
        _ => None,
    };
    workspace
        .update_in(cx, |workspace, window, cx| match read {
            Err(error) => workspace.report(FAILURE, &error, cx),
            Ok(source) if !is_import && !source.has_config() => {
                let text = tr!("Obsidian left no settings in this vault");
                workspace.show_toast(Toast::new(ToastKind::Info, text), cx);
            }
            Ok(source) => {
                let vault = workspace.vault().clone();
                let this = cx.weak_entity();
                let view = cx.new(|cx| {
                    let folder = is_import.then_some(earlier);
                    ObsidianDialog::new(source, folder, vault, this, window, cx)
                });
                workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
            }
        })
        .ok();
}

const APP: &str = "Obsidian";
const TITLE: Text = tr!("Import from Obsidian");

fn origin(source: &Source) -> Origin {
    Origin {
        record: "obsidian",
        source: source.id(),
    }
}

/// Asks how to import.
pub(crate) struct ObsidianDialog {
    source: Arc<Source>,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    /// Absent when only the settings of the open vault are used.
    folder: Option<Entity<TextField>>,
    /// That of an import of the same vault before.
    earlier: Option<VaultPath>,
    replaces_settings: bool,
    shares_settings: bool,
    problem: Option<String>,
    /// Whether the dialog tells what it does with each kind of file.
    shows_details: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ObsidianDialog {
    fn new(
        source: Source,
        folder: Option<Option<VaultPath>>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let earlier = folder.clone().flatten();
        let folder = folder.map(|earlier| {
            let folder = folder_field(&source.name(), earlier.as_ref(), &vault, window, cx);
            subscriptions.push(
                cx.subscribe_in(&folder, window, |this, _, event, window, cx| match event {
                    TextFieldEvent::Submitted => this.start(window, cx),
                    TextFieldEvent::Changed => {
                        this.problem = None;
                        cx.notify();
                    }
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                }),
            );
            folder
        });
        Self {
            replaces_settings: false,
            shares_settings: shares_settings(&vault, cx),
            source: Arc::new(source),
            vault,
            workspace,
            folder,
            earlier,
            problem: None,
            shows_details: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The folder that the user typed, or what is wrong with it.
    fn target(&self, cx: &Context<Self>) -> Result<Option<VaultPath>, String> {
        let folder = self.folder.as_ref();
        folder
            .map(|folder| typed_folder(folder, self.earlier.as_ref(), &self.vault, cx))
            .transpose()
    }

    fn start(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let started = self.target(cx).and_then(|folder| {
            let (source, replaces_settings) = (self.source.clone(), self.replaces_settings);
            let progress = Arc::new(Progress::default());
            let phase = Phase::Files(progress.clone());
            let run = async move |job: Job, cx: &mut AsyncApp| {
                run(job, source, folder, replaces_settings, progress, cx).await
            };
            Job::start(APP, phase, &self.vault, self.workspace.clone(), run, cx)
        });
        match started {
            Ok(()) => cx.emit(DismissEvent),
            Err(problem) => {
                self.problem = Some(problem);
                cx.notify();
            }
        }
    }

    fn options(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let source = &self.source;
        let look = match (source.has_config(), self.shares_settings) {
            (false, _) => "",
            (true, true) => {
                tr!("Themes from Obsidian come to this vault, to choose from.").as_str()
            }
            (true, false) => tr!(
                "Themes from Obsidian come to this vault, which takes the look it had there. \
                 What was already chosen on the Appearance page stays."
            )
            .as_str(),
        };
        let plugins = match source.has_config() {
            true => tr!("Plugins stay off until you turn them on.").as_str(),
            false => "",
        };
        let text = match &self.folder {
            Some(_) => tr!(
                "The original stays as it is. You can go on working while the notes come. {look} \
                 {plugins}"
            ),
            None => tr!(
                "{look} Templates, bookmarks, types of properties, keyboard shortcuts and the \
                 options of the graph are added too. {plugins} The notes stay as they are."
            ),
        };
        let change = self.folder.is_some().then(|| {
            Button::new("change", tr!("Change…"))
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.emit(DismissEvent);
                    this.workspace
                        .update(cx, |workspace, cx| choose_vault(workspace, window, cx))
                        .ok();
                }))
        });
        let without_settings =
            tr!("Obsidian has no settings in this folder, so only the files come.");
        let start = match &self.folder {
            Some(_) => tr!("Import"),
            None => tr!("Use Settings"),
        };
        let this = cx.weak_entity();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .child(source_title(
                OtherApp::Obsidian,
                source.name(),
                source.note_count(),
                source.attachment_count(),
                change,
                cx,
            ))
            .children(self.folder.as_ref().map(labeled_folder))
            .child(if source.has_config() {
                let label = tr!("Put attachments and daily notes where Obsidian did");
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
                self.details(tr!("What comes along"), cx)
                    .child(muted(text.trim(), cx)),
            )
            .children(
                self.problem
                    .as_ref()
                    .map(|problem| problem_line(problem, cx)),
            )
            .child(
                dialog_buttons()
                    .child(
                        Button::new("cancel", tr!("Cancel"))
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

    fn details(&self, label: Text, cx: &Context<Self>) -> Disclosure {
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
}

/// Brings the files into `folder`, or only the settings without one. It goes on when the files are
/// there, so that they get the settings that belong to them.
async fn run(
    job: Job,
    source: Arc<Source>,
    folder: Option<VaultPath>,
    replaces_settings: bool,
    progress: Arc<Progress>,
    cx: &mut AsyncApp,
) -> Result<Outcome> {
    let is_import = folder.is_some();
    let (mut outcome, preferences) = match folder {
        Some(folder) => {
            let origin = origin(&source);
            let target = job.target(&origin, folder, progress, cx).await?;
            let source = source.clone();
            let imported = cx.background_spawn(async move { import(&source, &target) });
            let (import, preferences) = imported.await?;
            let mut outcome = Outcome::of(&import);
            if import.stopped.is_some() {
                let text =
                    tr!("Themes, plugins and settings of Obsidian come at the end of the import.");
                outcome.notes.push(text.into());
                return Ok(outcome);
            }
            if let Some(line) = excluded_line(&preferences.excluded, &import) {
                outcome.add(DIFFERENT, [line]);
            }
            (outcome, preferences)
        }
        None => {
            let source = source.clone();
            let read = cx.background_spawn(async move { source.preferences() });
            let (preferences, findings) = read.await;
            let mut outcome = Outcome {
                title: tr!("The settings of Obsidian are in use").to_string(),
                is_whole: true,
                ..Outcome::default()
            };
            let findings = findings.map(Finding::text);
            let findings = findings.iter().map(|(finding, count, examples)| {
                (format!("{finding} ({count})"), Some(examples.join(", ")))
            });
            outcome.add(DIFFERENT, findings);
            (outcome, preferences)
        }
    };
    let read = cx.background_spawn(async move { (source.themes(), source.plugins()) });
    let (themes, plugins) = read.await;
    let steps = Arc::new(ThemeSteps::new(&themes));
    job.show(Phase::Themes(steps.clone()), cx);
    let vault = job.vault()?;
    let applied = apply(
        preferences,
        themes,
        steps,
        replaces_settings,
        vault.clone(),
        cx,
    )
    .await;
    let plugins = plugins::add(plugins, is_import, &vault, cx).await;
    add_settings(&mut outcome, applied, plugins, is_import);
    Ok(outcome)
}

const DIFFERENT: Text = tr!("Different here");

fn excluded_line(excluded: &[String], import: &Import) -> Option<(String, Option<String>)> {
    let line = tr!(
        "Files that Obsidian excluded are not excluded here. To take them out of the search and \
         of the file list too, add these to Excluded files on the General page"
    );
    let is_new = import.notes > 0 && !excluded.is_empty();
    is_new.then(|| (line.into(), Some(excluded.join(", "))))
}

/// Says what came into the settings of the vault.
fn add_settings(outcome: &mut Outcome, applied: Applied, plugins: Added, is_import: bool) {
    let hotkeys = applied.hotkeys;
    let came = [
        (applied.themes > 0).then(|| {
            let count = applied.themes;
            tr!(count, one: "{count} theme", other: "{count} themes")
        }),
        (plugins.count > 0).then(|| {
            let count = plugins.count;
            tr!(count, one: "{count} plugin", other: "{count} plugins")
        }),
        (applied.templates > 0).then(|| {
            let count = applied.templates;
            tr!(count, one: "{count} template", other: "{count} templates")
        }),
        (applied.bookmarks > 0).then(|| {
            let count = applied.bookmarks;
            tr!(count, one: "{count} bookmark", other: "{count} bookmarks")
        }),
        (applied.properties > 0).then(|| {
            let count = applied.properties;
            tr!(count, one: "{count} property type", other: "{count} property types")
        }),
        (hotkeys > 0).then(|| {
            let count = hotkeys;
            tr!(count, one: "{count} keyboard shortcut", other: "{count} keyboard shortcuts")
        }),
    ];
    outcome.added = came.into_iter().flatten().collect();
    for (is_there, name) in [
        (applied.has_look, tr!("the look")),
        (
            applied.has_settings,
            tr!("the places for attachments and daily notes"),
        ),
        (applied.has_graph, tr!("the options of the graph")),
    ] {
        outcome.added.extend(is_there.then(|| name.to_string()));
    }
    let problems = applied.problems.into_iter().chain(plugins.problems);
    outcome.add(tr!("Not added"), problems.map(|problem| (problem, None)));
    if !applied.shared_keys.is_empty() {
        let line = tr!("Shortcuts that run another command too. The Hotkeys page says which");
        outcome.add(
            DIFFERENT,
            [(line.into(), Some(applied.shared_keys.join(", ")))],
        );
    }
    if !plugins.kept.is_empty() {
        let line = tr!("Plugins that this vault had already stay as they were");
        outcome.add(DIFFERENT, [(line.into(), Some(plugins.kept.join(", ")))]);
    }
    if plugins.count > 0 && is_import {
        let line = tr!("Settings of plugins that name a folder still name the old one");
        outcome.add(DIFFERENT, [(line.into(), None)]);
    }
    outcome.offers = plugins.offers;
}

impl EventEmitter<DismissEvent> for ObsidianDialog {}

impl Focusable for ObsidianDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.folder {
            Some(folder) => folder.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl Render for ObsidianDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &self.folder {
            Some(_) => TITLE,
            None => tr!("Use Obsidian Settings"),
        };
        let this = cx.weak_entity();
        let header = DialogHeader::new(title, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        frame(&self.focus, header, self.options(cx))
    }
}
