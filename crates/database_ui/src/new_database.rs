use std::sync::Arc;

use gpui::{
    App, AppContext, AsyncApp, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, div, prelude::FluentBuilder,
};
use jiff::Timestamp;
use language::{Text, tr};
use markdown::patch_frontmatter;
use properties::{
    VaultSchema,
    database::{
        DatabaseConfig, Preset, PresetNote, PresetProperty, View, ViewKind, database_note_path,
        new_row_text,
    },
};
use property_ui::VaultProperties;
use templates::{Remote, SharedDatabase};
use templates_ui::{TemplatesEvent, VaultTemplates};
use ui::{
    Button, ButtonVariant, Checkbox, ChoicePill, ChoicePills, IconName, Label, LabelSize,
    ModalKind, TextField, TextFieldEvent, Tone, rems_from_px,
};
use vault::{FileName, VaultPath};
use workspace::{OpenVault, Workspace};

use crate::folders::open_folder;

const WIDTH: f32 = 420.;
const TALLEST_LIST: f32 = 240.;
const UNTITLED: Text = tr!("Untitled Database");

/// What the user chose for a new database.
struct Choice {
    name: FileName,
    parent: VaultPath,
    preset: Preset,
    has_samples: bool,
}

/// Asks for the name, the folder and the preset of a new database.
struct NewDatabase {
    workspace: WeakEntity<Workspace>,
    store: Entity<VaultTemplates>,
    built_in: Vec<Preset>,
    /// The template of the marketplace or of a link that the user chose.
    offered: Option<Arc<Preset>>,
    /// Whether the databases that the team shares are offered too.
    has_team: bool,
    chosen: Start,
    has_samples: bool,
    /// The name that came with the preset. It goes when the user chooses another one.
    suggested: String,
    name: Entity<TextField>,
    parent: Entity<TextField>,
    problem: Option<String>,
    _subscriptions: [Subscription; 3],
}

/// What a new database starts with.
#[derive(Clone, PartialEq)]
enum Start {
    Offered,
    /// The place of a preset of the app.
    BuiltIn(usize),
    /// The id of a database that the team shares.
    Team(String),
}

pub(crate) fn ask(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    ask_with(None, workspace, window, cx);
}

/// Shows the dialog with a template that everyone can use. Nothing is written before the user
/// creates the database.
pub(crate) fn offer(
    preset: Arc<Preset>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    window.activate_window();
    ask_with(Some(preset), workspace, window, cx);
}

fn ask_with(
    offered: Option<Arc<Preset>>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let presets = match Preset::built_in() {
        Ok(presets) => presets,
        Err(error) => return workspace.report(tr!("No database can be made").as_str(), &error, cx),
    };
    let parent = parent_folder(workspace, window, cx);
    let store = VaultTemplates::of(workspace.vault(), cx);
    store.update(cx, |store, cx| store.report(TemplatesEvent::Listed, cx));
    let has_team = workspace.vault().read(cx).settings(cx).templates.show_team;
    let handle = cx.weak_entity();
    let dialog = cx.new(|cx| {
        let mut dialog = NewDatabase::new(handle, store, presets, has_team, &parent, window, cx);
        if offered.is_some() {
            dialog.offered = offered;
            dialog.choose(Start::Offered, cx);
        }
        dialog
    });
    workspace.open_modal(ModalKind::Dialog, tr!("New database"), dialog, window, cx);
}

/// The selected folder, or the one of the selected file.
fn parent_folder(workspace: &Workspace, window: &Window, cx: &App) -> VaultPath {
    let Some(target) = workspace.target(window, cx) else {
        return VaultPath::root();
    };
    let files = workspace.vault().read(cx).files();
    match files.entry(&target).is_some_and(vault::Entry::is_folder) {
        true => target,
        false => target.parent().unwrap_or_else(VaultPath::root),
    }
}

/// What a preset brings, such as "Status, Owner · Table, Board".
fn description(preset: &Preset) -> String {
    let list = |names: Vec<&str>| Some(names.join(", ")).filter(|names| !names.is_empty());
    let name = |property: &PresetProperty| property.name.as_str().to_owned();
    let properties: Vec<_> = preset.properties.iter().map(name).collect();
    let properties = list(properties.iter().map(String::as_str).collect());
    let views = list(preset.views.iter().map(|view: &View| &*view.name).collect());
    let parts: Vec<_> = [properties, views].into_iter().flatten().collect();
    parts.join(" · ")
}

/// Whether the preset brings nothing but the table that every database starts with.
fn is_empty(preset: &Preset) -> bool {
    let is_table = |view: &View| view.kind == ViewKind::Table;
    preset.properties.is_empty()
        && preset.samples.is_empty()
        && preset.templates.is_empty()
        && preset.views.len() <= 1
        && preset.views.iter().all(is_table)
}

/// Adds what the preset needs to the schema. Returns the settings and the examples that fit it.
async fn build(
    preset: Preset,
    properties: &Entity<VaultProperties>,
    cx: &mut AsyncApp,
) -> anyhow::Result<(DatabaseConfig, Vec<PresetNote>)> {
    if is_empty(&preset) {
        return Ok((DatabaseConfig::default(), Vec::new()));
    }
    let built = properties.update(cx, |properties, cx| {
        properties.change(
            move |schema, types, factory| {
                let built = preset.build(schema, types, factory)?;
                *schema = built.schema;
                Ok((built.config, built.samples))
            },
            cx,
        )
    });
    Ok(built.await?)
}

/// The folder note first, so that its folder is a database as soon as it has notes.
fn files(
    config: &DatabaseConfig,
    samples: &[PresetNote],
    schema: &VaultSchema,
) -> anyhow::Result<(String, Vec<(FileName, String)>)> {
    let settings = patch_frontmatter("", &[config.change()])?.apply("");
    let now = Timestamp::now().into();
    let samples = samples.iter().map(|sample| {
        let name = FileName::parse(&format!("{}.md", sample.title))?;
        Ok((
            name,
            new_row_text(&sample.properties, &sample.body, schema, &now)?,
        ))
    });
    Ok((settings, samples.collect::<anyhow::Result<_>>()?))
}

/// Makes the folder with its notes, next to one that has the name already.
async fn create(
    choice: Choice,
    vault: &Entity<OpenVault>,
    cx: &mut AsyncApp,
) -> anyhow::Result<VaultPath> {
    let Choice {
        name,
        parent,
        preset,
        has_samples,
    } = choice;
    let properties = cx.update(|cx| VaultProperties::of(vault, cx));
    let (config, mut samples) = build(preset, &properties, cx).await?;
    if !has_samples {
        samples.clear();
    }
    let schema: Arc<VaultSchema> =
        properties.read_with(cx, |properties, _| properties.schema().clone());
    let (settings, samples) = files(&config, &samples, &schema)?;
    let wanted = parent.join(&name);
    let created = vault.read_with(cx, |vault, cx| {
        vault.run(
            move |vault| {
                let folder = vault.snapshot().available_path(&wanted);
                let note = VaultPath::parse(&database_note_path(folder.as_str()));
                let note = note.map_err(|_| vault::Error::NotFound(folder.clone()))?;
                vault.create(&note, settings)?;
                for (name, text) in samples {
                    let path = vault.snapshot().available_path(&folder.join(&name));
                    vault.create(&path, text)?;
                }
                Ok(folder)
            },
            cx,
        )
    });
    Ok(created.await?)
}

impl NewDatabase {
    fn new(
        workspace: WeakEntity<Workspace>,
        store: Entity<VaultTemplates>,
        built_in: Vec<Preset>,
        has_team: bool,
        parent: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| TextField::new(tr!("Name"), window, cx).placeholder(UNTITLED));
        let folder = cx.new(|cx| {
            let mut field =
                TextField::new(tr!("Folder"), window, cx).placeholder(tr!("Vault folder"));
            field.set_text(parent.as_str(), cx);
            field
        });
        let [of_name, of_folder] = [&name, &folder].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted => this.submit(window, cx),
                TextFieldEvent::Changed => {
                    this.problem = None;
                    cx.notify();
                }
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            })
        });
        Self {
            workspace,
            _subscriptions: [
                of_name,
                of_folder,
                cx.observe(&store, |this, _, cx| this.follow_team(cx)),
            ],
            store,
            built_in,
            offered: None,
            has_team,
            chosen: Start::BuiltIn(0),
            has_samples: true,
            suggested: String::new(),
            name,
            parent: folder,
            problem: None,
        }
    }

    fn choice(&self, cx: &App) -> anyhow::Result<Option<Choice>> {
        let Some(preset) = self.preset(&self.chosen, cx) else {
            return Ok(None);
        };
        let name = self.name.read(cx).text(cx);
        let name = Some(name.trim()).filter(|name| !name.is_empty());
        Ok(Some(Choice {
            name: FileName::parse(name.unwrap_or(UNTITLED.as_str()))?,
            parent: VaultPath::root().resolve(self.parent.read(cx).text(cx).trim())?,
            preset,
            has_samples: self.has_samples,
        }))
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = match self.choice(cx) {
            Ok(Some(choice)) => choice,
            Ok(None) => return,
            Err(error) => {
                self.problem = Some(error.to_string());
                return cx.notify();
            }
        };
        cx.emit(DismissEvent);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| start(choice, workspace, window, cx))
                .ok();
        });
    }

    /// What the team shares, unless the settings hide it.
    fn team(&self, cx: &App) -> Arc<[SharedDatabase]> {
        match self.has_team {
            true => self.store.read(cx).databases().clone(),
            false => Arc::default(),
        }
    }

    fn preset(&self, start: &Start, cx: &App) -> Option<Preset> {
        match start {
            Start::Offered => self.offered.as_deref().cloned(),
            Start::BuiltIn(index) => self.built_in.get(*index).cloned(),
            Start::Team(id) => {
                let team = self.team(cx);
                let shared = team.iter().find(|shared| shared.remote.id == *id)?;
                Some(shared.preset.clone())
            }
        }
    }

    /// Someone may have stopped sharing the chosen database.
    fn follow_team(&mut self, cx: &mut Context<Self>) {
        if self.preset(&self.chosen, cx).is_none() {
            self.choose(Start::BuiltIn(0), cx);
        }
        cx.notify();
    }

    fn choose(&mut self, start: Start, cx: &mut Context<Self>) {
        let Some(preset) = self.preset(&start, cx) else {
            return;
        };
        self.chosen = start;
        let suggested = match is_empty(&preset) {
            true => String::new(),
            false => preset.name,
        };
        let before = std::mem::replace(&mut self.suggested, suggested);
        self.name.update(cx, |field, cx| {
            if field.text(cx) == before {
                field.set_text(&self.suggested, cx);
            }
        });
        cx.notify();
    }

    /// What the user can start with, by name, and what each of them brings.
    fn starts(&self, cx: &App) -> Vec<(Start, String, String)> {
        let offered = self.offered.as_deref().into_iter();
        let offered =
            offered.map(|preset| (Start::Offered, preset.name.clone(), description(preset)));
        let built_in = self.built_in.iter().enumerate().map(|(index, preset)| {
            let start = Start::BuiltIn(index);
            (start, preset.name.clone(), description(preset))
        });
        let team = self.team(cx);
        let team = team.iter().map(|SharedDatabase { remote, preset }| {
            let detail = [origin(remote), description(preset)];
            let detail = detail.into_iter().filter(|part| !part.is_empty());
            let detail = detail.collect::<Vec<_>>().join(" · ");
            (Start::Team(remote.id.clone()), preset.name.clone(), detail)
        });
        offered.chain(built_in).chain(team).collect()
    }

    fn preset_list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let starts = self.starts(cx);
        let chosen = starts.iter().position(|(start, ..)| *start == self.chosen);
        let detail = chosen.map(|chosen| starts[chosen].2.clone());
        let pills = starts
            .iter()
            .map(|(start, name, _)| match start {
                Start::Team(_) => ChoicePill::new(name.clone()).icon(IconName::Users),
                Start::Offered | Start::BuiltIn(_) => ChoicePill::new(name.clone()),
            })
            .collect::<Vec<_>>();
        let page = cx.weak_entity();
        let pills = ChoicePills::new("presets", tr!("Start With"), pills, chosen).on_select(
            move |index, _, cx| {
                let start = starts[index].0.clone();
                page.update(cx, |page, cx| page.choose(start, cx)).ok();
            },
        );
        let pills = div()
            .id("preset-list")
            .max_h(rems_from_px(TALLEST_LIST))
            .overflow_y_scroll()
            .child(pills);
        // Its line stays, so that the dialog keeps its size.
        let detail = div()
            .h(rems_from_px(20.))
            .truncate()
            .child(small(detail.unwrap_or_default()));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(pills)
            .child(detail)
    }
}

fn start(
    choice: Choice,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let vault = workspace.vault().clone();
    cx.spawn_in(window, async move |workspace, cx| {
        let created = create(choice, &vault, cx).await;
        workspace
            .update_in(cx, |workspace, window, cx| match created {
                Ok(folder) => open_folder(workspace, &folder, window, cx),
                Err(error) => {
                    workspace.report(tr!("The database was not made").as_str(), &error, cx)
                }
            })
            .ok();
    })
    .detach();
}

fn origin(remote: &Remote) -> String {
    match &remote.shared_by {
        Some(owner) => tr!("Shared by {owner}"),
        None => String::new(),
    }
}

fn small(text: impl Into<gpui::SharedString>) -> Label {
    Label::new(text).size(LabelSize::Small).tone(Tone::Muted)
}

fn labelled(label: Text, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(4.))
        .child(small(label))
        .child(control)
}

impl EventEmitter<DismissEvent> for NewDatabase {}

impl Focusable for NewDatabase {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Render for NewDatabase {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.preset(&self.chosen, cx);
        let page = cx.weak_entity();
        let has_no_samples = chosen
            .as_ref()
            .is_none_or(|preset| preset.samples.is_empty());
        let samples = Checkbox::new("samples", tr!("Add example notes"), self.has_samples)
            .on_toggle(move |has_samples, _, cx| {
                page.update(cx, |page, cx| {
                    page.has_samples = has_samples;
                    cx.notify();
                })
                .ok();
            });
        // Its line stays, so that the dialog keeps its size.
        let samples = div()
            .when(has_no_samples, |line| line.invisible())
            .child(samples);
        let problem = self.problem.clone();
        let problem =
            problem.map(|problem| Label::new(problem).size(LabelSize::Small).tone(Tone::Error));
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let sharing = match &self.chosen {
            Start::Team(id) => {
                let id = id.clone();
                let manage = Button::new("sharing", tr!("Sharing…"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.emit(DismissEvent);
                        let event = TemplatesEvent::Managed(id.clone());
                        this.store.update(cx, |store, cx| store.report(event, cx));
                    }));
                Some(manage)
            }
            Start::Offered | Start::BuiltIn(_) => None,
        };
        let create = Button::new("create", tr!("Create Database"))
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        div()
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(Label::new(tr!("New Database")).size(LabelSize::Large))
            .child(labelled(tr!("Name"), self.name.clone()))
            .child(labelled(tr!("Folder"), self.parent.clone()))
            .child(labelled(tr!("Start With"), self.preset_list(cx)))
            .child(samples)
            .children(problem)
            .child(
                div()
                    .flex()
                    .gap(rems_from_px(8.))
                    .children(sharing)
                    .child(div().flex_1())
                    .child(cancel)
                    .child(
                        div()
                            .debug_selector(|| "create-database".to_owned())
                            .child(create),
                    ),
            )
    }
}
