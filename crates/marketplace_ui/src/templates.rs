use std::{sync::Arc, time::Duration};

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, Entity, IntoElement, ParentElement,
    ScrollHandle, SharedString, Styled, Subscription, Task, Window, div,
};
use jiff::{Timestamp, Zoned, civil::Date, tz::TimeZone};
use language::{Text, long_date_with_year, tr};
use markdown_ui::ReadingText;
use properties::{PropertyMap, database::Preset};
use settings_ui::{SettingsRow, SettingsSection, VaultConfig};
use sync::wire::{PublicTemplate, TemplateKind};
use sync_client::{Error, ServerUrl, TemplateSlug};
use sync_ui::{SyncAccount, SyncServices, VaultSync, sentence, sharing_problem};
use templates::{Bundle, BundleError, Library, NewTemplate, Origin, Remote, Template};
use templates_ui::{TemplatesEvent, VaultTemplates, unknown_values_note};
use ui::{
    Button, ButtonVariant, IconName, Label, ListRow, SegmentedControl, Spinner, ThemeContext, Tone,
    rems_from_px,
};
use workspace::AppLink;

use crate::{
    detail::detail_header,
    page::{list_group, list_note, list_problem},
    store::Loaded,
};

/// How long the user has to stop typing before the server is asked.
const PATIENCE: Duration = Duration::from_millis(300);
const NO_SERVER: Text = tr!(
    "Templates come from a sync server, and this vault has none. Choose one in the Sync settings."
);

/// A link to a template that is not in the marketplace, or is.
#[derive(Clone)]
pub(crate) struct TemplateLink {
    slug: TemplateSlug,
    /// Nothing for the official server in a build that has none.
    server: Option<ServerUrl>,
}

impl TemplateLink {
    pub(crate) fn of(link: &AppLink, cx: &App) -> Option<Self> {
        let server = link.parameter("server").map(|server| server.parse());
        let official = || cx.global::<SyncServices>().official.clone();
        Some(Self {
            slug: link.path().parse().ok()?,
            server: server.transpose().ok()?.or_else(official),
        })
    }
}

/// A template with its own page, before the user adds it.
struct Chosen {
    slug: TemplateSlug,
    origin: Origin,
    /// The server that a link names.
    server: Option<ServerUrl>,
    content: Loaded<Opened>,
    step: Step,
}

struct Opened {
    template: PublicTemplate,
    bundle: Bundle,
    /// The values in it that do not exist.
    unknown: Option<SharedString>,
}

/// How far adding a template to the vault is.
enum Step {
    Looking,
    Adding,
    /// The vault has this version of it, as the template with this id.
    Added {
        id: String,
        version: Option<u64>,
    },
    Failed(SharedString),
}

impl Step {
    fn added(template: Template) -> Self {
        let version = template.remote.and_then(|remote| remote.version.as_u64());
        Self::Added {
            id: template.id,
            version,
        }
    }
}

/// The templates that everyone can use, from the server that this vault syncs with. Strangers wrote
/// them, so everything here is only shown until the user adds it.
pub(crate) struct TemplateMarket {
    window: AnyWindowHandle,
    sync: Option<Entity<VaultSync>>,
    server: Option<ServerUrl>,
    /// Whether the user came here. Before that, nothing asks the server.
    is_started: bool,
    kind: Option<TemplateKind>,
    query: String,
    listed: Loaded<Vec<PublicTemplate>>,
    listing: Option<Task<()>>,
    chosen: Option<Chosen>,
    opening: Task<()>,
    reading: Option<Entity<ReadingText>>,
    /// Of the page around the chosen template.
    scroll: ScrollHandle,
    _sync: Option<Subscription>,
}

fn problem(error: &Error) -> SharedString {
    match error {
        Error::NotFound => {
            tr!("It is not on the server. Its author may have stopped sharing it.").into()
        }
        Error::AnswerTooLong => tr!("It is larger than a template can be.").into(),
        error => sharing_problem(error),
    }
}

fn read(template: PublicTemplate, content: &[u8]) -> Result<Opened, SharedString> {
    let mut bundle = Bundle::parse_public(content).map_err(|error| unreadable(&error))?;
    let name = template.name.clone();
    match &mut bundle {
        Bundle::Note(note) => {
            note.name = name;
            note.description.clone_from(&template.description);
        }
        Bundle::Database(preset) => preset.name = name,
    }
    let unknown = match &bundle {
        Bundle::Note(note) => {
            let sources = [&note.target_folder_pattern, &note.body];
            let sources = sources.into_iter().chain(&note.file_name_pattern);
            unknown_values_note(sources, note.custom_placeholders.as_ref())
        }
        Bundle::Database(_) => None,
    };
    Ok(Opened {
        template,
        bundle,
        unknown,
    })
}

fn unreadable(error: &BundleError) -> SharedString {
    match error {
        BundleError::Format
        | BundleError::TooLarge
        | BundleError::ExampleName(_)
        | BundleError::Properties(_) => sentence(error),
        error => {
            log::warn!("a template of the server is damaged: {error}");
            tr!("It is damaged. Only its author can repair it.").into()
        }
    }
}

/// What to do with a template: nothing yet, or show the copy that the vault has.
fn first_step(library: Option<&Library>, slug: &TemplateSlug) -> Step {
    let copy = library.map(|library| library.copy_of_public(slug.as_str()));
    match copy.transpose() {
        Ok(copy) => copy.flatten().map_or(Step::Looking, Step::added),
        Err(error) => {
            log::warn!("cannot tell whether the vault has a template: {error}");
            Step::Looking
        }
    }
}

fn kind_name(kind: TemplateKind) -> Text {
    match kind {
        TemplateKind::Note => tr!("Note template"),
        TemplateKind::Database => tr!("Database template"),
    }
}

fn about(template: &PublicTemplate) -> String {
    let owner = Some(template.owner_name.trim()).filter(|owner| !owner.is_empty());
    let owner = owner.map(|owner| tr!("By {owner}"));
    let parts = owner
        .into_iter()
        .chain([kind_name(template.kind).to_string()]);
    parts.collect::<Vec<_>>().join(" · ")
}

fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    match names.collect::<Vec<_>>().join(", ") {
        names if names.is_empty() => tr!("None").to_string(),
        names => names,
    }
}

impl TemplateMarket {
    pub(crate) fn new(
        config: &Entity<VaultConfig>,
        scroll: ScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sync = VaultSync::of_config(config, cx);
        Self {
            window: window.window_handle(),
            _sync: sync
                .as_ref()
                .map(|sync| cx.observe(sync, |this, _, cx| this.follow_server(cx))),
            server: sync.as_ref().and_then(|sync| sync.read(cx).server(cx)),
            sync,
            is_started: false,
            kind: None,
            query: String::new(),
            listed: Loaded::Loading,
            listing: None,
            chosen: None,
            opening: Task::ready(()),
            reading: None,
            scroll,
        }
    }

    /// Whether one template shows, and not the list.
    pub(crate) fn is_open(&self) -> bool {
        self.chosen.is_some()
    }

    pub(crate) fn is_listing(&self) -> bool {
        self.listing.is_some()
    }

    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        if !self.is_started {
            self.is_started = true;
            self.refresh(cx);
        }
    }

    pub(crate) fn search(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        if self.is_started {
            self.ask(PATIENCE, cx);
        }
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.ask(Duration::ZERO, cx);
    }

    pub(crate) fn open_link(&mut self, link: TemplateLink, cx: &mut Context<Self>) {
        self.choose(link.slug, Origin::Link, link.server, cx);
    }

    fn follow_server(&mut self, cx: &mut Context<Self>) {
        let server = self.sync.as_ref();
        let server = server.and_then(|sync| sync.read(cx).server(cx));
        if server == self.server && !self.waits_for_settings(cx) {
            return;
        }
        self.server = server;
        if self.is_started {
            self.listed = Loaded::Loading;
            self.refresh(cx);
        }
        if self.chosen.is_some() {
            self.open(cx);
        }
    }

    /// Whether something waits for the sync settings of the vault, which are there now.
    fn waits_for_settings(&self, cx: &App) -> bool {
        let is_waiting = matches!(self.listed, Loaded::Loading) && self.listing.is_none();
        self.is_started && is_waiting && self.settings_are_read(cx)
    }

    fn settings_are_read(&self, cx: &App) -> bool {
        let sync = self.sync.as_ref();
        sync.is_none_or(|sync| sync.read(cx).link().is_some())
    }

    /// The account of the server, or what the user reads without one. Nothing while the settings of
    /// the vault are not read yet.
    fn account(&self, cx: &mut App) -> Option<Result<Entity<SyncAccount>, SharedString>> {
        match &self.server {
            Some(server) => Some(Ok(SyncAccount::on(server, cx))),
            None => self
                .settings_are_read(cx)
                .then(|| Err(SharedString::new_static(NO_SERVER.as_str()))),
        }
    }

    fn ask(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.listing = None;
        cx.notify();
        let account = match self.account(cx) {
            Some(Ok(account)) => account,
            Some(Err(problem)) => {
                self.listed = Loaded::Failed(problem);
                return;
            }
            None => return,
        };
        let (kind, query) = (self.kind, self.query.clone());
        self.listing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let answer =
                account.read_with(cx, |account, cx| account.public_templates(kind, query, cx));
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.listing = None;
                this.listed = match answer {
                    Ok(templates) => Loaded::Ready(templates),
                    Err(Error::NotFound) => {
                        Loaded::Failed(tr!("This server has no templates for everyone.").into())
                    }
                    Err(error) => Loaded::Failed(problem(&error)),
                };
                cx.notify();
            })
            .ok();
        }));
    }

    fn choose(
        &mut self,
        slug: TemplateSlug,
        origin: Origin,
        server: Option<ServerUrl>,
        cx: &mut Context<Self>,
    ) {
        self.chosen = Some(Chosen {
            slug,
            origin,
            server,
            content: Loaded::Loading,
            step: Step::Looking,
        });
        self.open(cx);
        self.scroll.set_offset(gpui::Point::default());
    }

    /// Reads the chosen template. The server of the vault is the only one that is asked.
    fn open(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        self.opening = Task::ready(());
        cx.notify();
        let account = self.account(cx);
        let Some(chosen) = &mut self.chosen else {
            return;
        };
        chosen.content = Loaded::Loading;
        let elsewhere = chosen.server.as_ref();
        let elsewhere = elsewhere.filter(|server| Some(*server) != self.server.as_ref());
        let account = match (account, elsewhere) {
            (None, _) => return,
            (Some(_), Some(server)) => {
                let problem = tr!(
                    "This template is on {server}, which is not the server of this vault. Pitaya \
                     did not ask that server for anything."
                );
                chosen.content = Loaded::Failed(problem.into());
                return;
            }
            (Some(Err(problem)), None) => {
                chosen.content = Loaded::Failed(problem);
                return;
            }
            (Some(Ok(account)), None) => account,
        };
        let answer = account.read(cx).public_template(chosen.slug.clone(), cx);
        let slug = chosen.slug.clone();
        let library = self.templates(cx);
        let library = library.map(|store| store.read(cx).library().clone());
        let window = self.window;
        self.opening = cx.spawn(async move |this, cx| {
            let opened = match answer.await {
                Ok((template, content)) => {
                    let read = async move {
                        let step = first_step(library.as_ref(), &slug);
                        Ok((read(template, &content)?, step))
                    };
                    cx.background_spawn(read).await
                }
                Err(error) => Err(problem(&error)),
            };
            let shown = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| this.show(opened, window, cx))
            });
            if let Err(error) = shown.flatten() {
                log::debug!("nobody waits for the template any more: {error}");
            }
        });
    }

    fn show(
        &mut self,
        opened: Result<(Opened, Step), SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chosen) = &mut self.chosen else {
            return;
        };
        chosen.content = match opened {
            Ok((opened, step)) => {
                chosen.step = step;
                if let Bundle::Note(note) = &opened.bundle {
                    let text = SharedString::from(note.body.clone());
                    self.reading = Some(cx.new(|cx| ReadingText::new(text, window, cx)));
                }
                Loaded::Ready(opened)
            }
            Err(problem) => Loaded::Failed(problem),
        };
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.chosen = None;
        self.reading = None;
        self.opening = Task::ready(());
        self.start(cx);
        self.scroll.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn templates(&self, cx: &mut App) -> Option<Entity<VaultTemplates>> {
        let vault = self.sync.as_ref()?.read(cx).open_vault()?;
        Some(VaultTemplates::of(&vault, cx))
    }

    fn add(&mut self, note: NewTemplate, cx: &mut Context<Self>) {
        let store = self.templates(cx);
        let (Some(store), Some(chosen)) = (store, &mut self.chosen) else {
            return;
        };
        let Loaded::Ready(opened) = &chosen.content else {
            return;
        };
        let owner = opened.template.owner_name.trim();
        let remote = Remote {
            id: chosen.slug.to_string(),
            version: opened.template.version.into(),
            shared_by: Some(owner.to_owned()).filter(|owner| !owner.is_empty()),
            group: None,
        };
        chosen.step = Step::Adding;
        cx.notify();
        let (slug, origin) = (chosen.slug.clone(), chosen.origin);
        let library = store.read(cx).library().clone();
        let added = cx.background_spawn(async move {
            library.create_public(note, origin, remote, &Zoned::now())
        });
        cx.spawn(async move |this, cx| {
            let added = added.await;
            if added.is_ok() {
                store.update(cx, |_, cx| cx.notify());
            }
            this.update(cx, |this, cx| {
                let chosen = this.chosen.as_mut();
                if let Some(chosen) = chosen.filter(|chosen| chosen.slug == slug) {
                    chosen.step = match added {
                        Ok(template) => Step::added(template),
                        Err(error) => Step::Failed(sentence(&error)),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn report(&self, event: TemplatesEvent, cx: &mut Context<Self>) {
        if let Some(store) = self.templates(cx) {
            store.update(cx, |store, cx| store.report(event, cx));
        }
    }

    pub(crate) fn render_kinds(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        const KINDS: [Option<TemplateKind>; 3] =
            [None, Some(TemplateKind::Note), Some(TemplateKind::Database)];
        let selected = KINDS.iter().position(|kind| *kind == self.kind);
        SegmentedControl::new(
            "marketplace-template-kind",
            tr!("Which templates to show"),
            [tr!("All"), tr!("Notes"), tr!("Databases")],
            selected.unwrap_or_default(),
        )
        .on_select(cx.processor(|this, index: usize, _, cx| {
            this.kind = KINDS[index];
            this.refresh(cx);
        }))
    }

    pub(crate) fn render_list(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let templates = match &self.listed {
            Loaded::Loading => {
                let spinner = Spinner::new("templates-loading", tr!("Loading"));
                let place = div().flex().justify_center().p(rems_from_px(20.));
                return vec![place.child(spinner).into_any_element()];
            }
            Loaded::Failed(problem) => {
                let this = cx.weak_entity();
                let retry = move |cx: &mut App| {
                    this.update(cx, Self::refresh).ok();
                };
                return vec![list_problem(
                    tr!("The templates did not load"),
                    problem.clone(),
                    retry,
                    cx,
                )];
            }
            Loaded::Ready(templates) => templates,
        };
        if templates.is_empty() {
            let nothing = match (self.query.trim(), self.kind) {
                ("", None) => tr!("The marketplace has no templates"),
                ("", Some(TemplateKind::Note)) => tr!("The marketplace has no note templates"),
                ("", Some(TemplateKind::Database)) => {
                    tr!("The marketplace has no database templates")
                }
                _ => tr!("Nothing matches your search"),
            };
            return vec![list_note(nothing).into_any_element()];
        }
        let chosen = self.chosen.as_ref().map(|chosen| chosen.slug.as_str());
        let rows = templates.iter().map(|template| {
            let slug = template.slug.clone();
            let id = SharedString::from(format!("template-{slug}"));
            ListRow::new(id, template.name.clone())
                .icon(match template.kind {
                    TemplateKind::Note => IconName::FileText,
                    TemplateKind::Database => IconName::Table,
                })
                .selected(chosen == Some(&*template.slug))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Ok(slug) = slug.parse() {
                        this.choose(slug, Origin::Market, None, cx);
                    }
                }))
        });
        vec![
            list_group(tr!("Discover"))
                .children(rows)
                .into_any_element(),
        ]
    }

    fn render_action(&self, opened: &Opened, step: &Step, cx: &Context<Self>) -> Vec<AnyElement> {
        let note = match &opened.bundle {
            Bundle::Note(note) => note.clone(),
            Bundle::Database(preset) => {
                let preset = Arc::new(preset.clone());
                let create = Button::new("template-create", tr!("Create Database…")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.report(TemplatesEvent::Offered(preset.clone()), cx);
                    }),
                );
                return vec![create.into_any_element()];
            }
        };
        match step {
            Step::Adding => vec![Spinner::new("template-adding", tr!("Adding")).into_any_element()],
            Step::Added { id, version } => {
                let id = id.clone();
                let latest = opened.template.version;
                let older = version.filter(|version| *version < latest);
                let show = Button::new("template-show", tr!("Open"))
                    .variant(ButtonVariant::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.report(TemplatesEvent::Shown(id.clone()), cx);
                    }));
                let added = match older {
                    Some(version) => tr!("Version {version} is in your templates"),
                    None => tr!("In your templates").to_string(),
                };
                let added = Label::new(added).tone(Tone::Muted);
                let mut parts = vec![added.into_any_element(), show.into_any_element()];
                if older.is_some() {
                    let add = Button::new("template-add", tr!("Add Version {latest}"))
                        .on_click(cx.listener(move |this, _, _, cx| this.add(note.clone(), cx)));
                    parts.push(add.into_any_element());
                }
                parts
            }
            Step::Looking | Step::Failed(_) => {
                let add = Button::new("template-add", tr!("Add to Vault"))
                    .on_click(cx.listener(move |this, _, _, cx| this.add(note.clone(), cx)));
                vec![add.into_any_element()]
            }
        }
    }

    fn render_opened(&self, opened: &Opened, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(chosen) = &self.chosen else {
            return Vec::new();
        };
        let template = &opened.template;
        let header = detail_header(
            template.name.clone(),
            about(template),
            template.description.clone(),
            self.render_action(opened, &chosen.step, cx),
            cx,
        );
        let mut parts = vec![header.into_any_element()];
        if let Step::Failed(problem) = &chosen.step {
            let row = SettingsRow::new("template.failed", tr!("The template was not added"))
                .problem(Some(problem.clone()));
            parts.push(SettingsSection::untitled().child(row).into_any_element());
        }
        match &opened.bundle {
            Bundle::Note(note) => {
                let theme = cx.theme();
                let preview = div()
                    .p(rems_from_px(16.))
                    .rounded(theme.metrics.card_radius)
                    .border_1()
                    .border_color(theme.colors.border)
                    .children(self.reading.clone());
                parts.push(preview.into_any_element());
                parts.push(note_information(opened, note).into_any_element());
            }
            Bundle::Database(preset) => {
                parts.push(database_information(template, preset).into_any_element());
            }
        }
        parts
    }
}

fn long_day(day: Date) -> String {
    let (month, number) = (day.month().unsigned_abs(), day.day().unsigned_abs());
    long_date_with_year(day.year(), month, number)
}

fn version_row(template: &PublicTemplate) -> SettingsRow {
    let updated = template.updated_at.parse::<Timestamp>().ok();
    let updated = updated.map(|at| long_day(at.to_zoned(TimeZone::system()).date()));
    let text = match updated {
        Some(day) => format!("{} · {day}", template.version),
        None => template.version.to_string(),
    };
    SettingsRow::new("template.version", tr!("Version"))
        .child(Label::new(text).tone(Tone::Secondary))
}

fn note_information(opened: &Opened, note: &NewTemplate) -> SettingsSection {
    let folder = match note.target_folder_pattern.trim() {
        "" => tr!("The vault folder").as_str(),
        folder => folder,
    };
    let values = note.custom_placeholders.iter().flatten();
    let values = list(values.map(|(name, _)| name.as_str()));
    let properties = PropertyMap::read(&note.body);
    let properties = match &properties {
        Ok(properties) => list(properties.keys()),
        Err(_) => tr!("They cannot be read").to_string(),
    };
    SettingsSection::new(tr!("Information"))
        .footer(tr!(
            "Someone else wrote this template. Nothing is saved before you add it. Pictures do \
             not show here."
        ))
        .child(version_row(&opened.template))
        .child(
            SettingsRow::new("template.folder", tr!("New notes go to"))
                .description(folder.to_owned()),
        )
        .child(SettingsRow::new("template.properties", tr!("Properties")).description(properties))
        .child(
            SettingsRow::new("template.values", tr!("Custom values"))
                .description(values)
                .problem(opened.unknown.clone()),
        )
}

fn database_information(template: &PublicTemplate, preset: &Preset) -> SettingsSection {
    let row = |id: &'static str, label: Text, names: String| {
        SettingsRow::new(id, label).description(names)
    };
    let properties = preset.properties.iter();
    let properties = properties.map(|property| property.name.as_str());
    let views = preset.views.iter().map(|view| &*view.name);
    let rows = preset.templates.iter().map(|template| &*template.name);
    let examples = preset.samples.iter().map(|sample| sample.title.as_str());
    SettingsSection::new(tr!("Information"))
        .footer(tr!(
            "Someone else wrote this template. Nothing is saved before you create the database, \
             and you can leave the example notes out."
        ))
        .child(version_row(template))
        .child(row(
            "template.properties",
            tr!("Properties"),
            list(properties),
        ))
        .child(row("template.views", tr!("Views"), list(views)))
        .child(row("template.rows", tr!("Row templates"), list(rows)))
        .child(row(
            "template.examples",
            tr!("Example notes"),
            list(examples),
        ))
}

impl TemplateMarket {
    pub(crate) fn render_chosen(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let page = div().flex().flex_col().gap(rems_from_px(20.));
        let page = match &self.chosen.as_ref()?.content {
            Loaded::Loading => page.child(Spinner::new("template-loading", tr!("Loading"))),
            Loaded::Failed(problem) => {
                let row =
                    SettingsRow::new("template.problem", tr!("This template cannot be shown"))
                        .problem(Some(problem.clone()));
                page.child(SettingsSection::untitled().child(row))
            }
            Loaded::Ready(opened) => page.children(self.render_opened(opened, cx)),
        };
        Some(page.into_any_element())
    }
}
