use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Rems, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, canvas, div,
    prelude::FluentBuilder, relative,
};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use language::{Text, long_date, tr};
use live_index::title;
use row_list::{FilterChanged, FilteredList, Row, RowList, RowListEvent, RowPlace, RowTitle};
use serde_json::{Value, json};
use templates::{Library, NoteRequest, Origin, Template, TemplateError, group_templates};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, MenuItem, Popover,
    ThemeContext, Toast, ToastKind, Tone, rems_from_px,
};
use vault::{VaultEvent, VaultPath};
use workspace::{
    Commands, Flushed, Item, ItemEvent, ItemKind, Location, OpenItem, OpenVaultEvent, Workspace,
};

use crate::{
    NoteLook, SHARE_TEMPLATE, TemplatesEvent, VaultTemplates, actions,
    template_form::{Content, TemplateForm, TemplateLeft, TemplateSaved},
};

const LIST_WIDTH: Rems = rems_from_px(300.);
const LOOK_WIDTH: Rems = rems_from_px(680.);
/// Below this the list and the template show one after the other.
const TWO_COLUMNS: Rems = rems_from_px(720.);
const FOLDER: &str = ".pitaya/templates";

/// What the page shows of a template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Showing {
    /// How a note from it starts, next to the list.
    #[default]
    Look,
    /// The text and the fields, for the user to change.
    Text,
}

/// Shows the page with a template, or with the one that it showed before.
pub fn open_templates(
    id: Option<&str>,
    showing: Showing,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let location = Location::new(TemplatesPage::ID, None, json!({ "templateId": id }));
    workspace.open(location, window, cx);
    let item = workspace.pane().read(cx).active_item();
    if let Some(page) = item.and_then(|item| item.downcast::<TemplatesPage>()) {
        page.update(cx, |page, cx| {
            if let Some(id) = id {
                page.wanted = Some(id.to_owned());
                page.is_open = true;
            }
            page.showing = showing;
            page.reload(window, cx);
        });
    }
}

/// The templates of the vault, and a form for the selected one.
pub struct TemplatesPage {
    store: Entity<VaultTemplates>,
    library: Library,
    workspace: WeakEntity<Workspace>,
    templates: Vec<Template>,
    /// The template to show as soon as the list and its text are there.
    wanted: Option<String>,
    form: Option<Entity<TemplateForm>>,
    look: Option<Look>,
    looking: Task<()>,
    showing: Showing,
    /// Whether a page that is too narrow for both shows the template and not the list.
    is_open: bool,
    width: Pixels,
    filtered: Entity<FilteredList<TemplateRow>>,
    loading: Task<()>,
    opening: Task<()>,
    _form_events: Option<[Subscription; 2]>,
    _subscriptions: [Subscription; 4],
}

/// How a note from the shown template starts, and where it goes.
struct Look {
    note: Entity<NoteLook>,
    folder: SharedString,
    file_name: SharedString,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TemplateRow {
    Title(SharedString),
    Template {
        id: String,
        name: SharedString,
        is_shown: bool,
    },
}

impl Row for TemplateRow {
    type Key = String;

    fn key(&self) -> Option<String> {
        match self {
            Self::Title(_) => None,
            Self::Template { id, .. } => Some(id.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        match self {
            Self::Title(title) => RowTitle::new(title.clone()).into_any_element(),
            Self::Template { name, is_shown, .. } => place
                .list_row(name.clone())
                .selected(*is_shown || place.is_selected)
                .into_any_element(),
        }
    }
}

impl TemplatesPage {
    pub const ID: &'static str = "templates";

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Templates"), open).icon(IconName::LayoutTemplate)
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let list = cx.new(|cx| RowList::new(tr!("Templates"), cx));
        let filtered =
            cx.new(|cx| FilteredList::new(tr!("Find a Template"), list.clone(), window, cx));
        let store = VaultTemplates::of(&vault, cx);
        let mut page = Self {
            _subscriptions: [
                cx.observe_in(&store, window, |this, store, window, cx| {
                    this.library = store.read(cx).library().clone();
                    this.reload(window, cx);
                }),
                cx.subscribe(&filtered, |this, _, _: &FilterChanged, cx| {
                    this.show_rows(cx);
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    if let RowListEvent::Opened(TemplateRow::Template { id, .. }) = event {
                        this.is_open = true;
                        this.show(id, window, cx);
                        cx.notify();
                    }
                }),
                cx.subscribe_in(&vault, window, |this, _, event, window, cx| {
                    if changes_templates(event) {
                        this.reload(window, cx);
                    }
                }),
            ],
            library: store.read(cx).library().clone(),
            store,
            workspace,
            templates: Vec::new(),
            wanted: location.state["templateId"].as_str().map(str::to_owned),
            form: None,
            look: None,
            looking: Task::ready(()),
            showing: Showing::default(),
            is_open: false,
            width: Pixels::ZERO,
            filtered,
            loading: Task::ready(()),
            opening: Task::ready(()),
            _form_events: None,
        };
        page.store
            .update(cx, |store, cx| store.report(TemplatesEvent::Listed, cx));
        page.reload(window, cx);
        page
    }

    pub fn rows(&self, cx: &App) -> Vec<TemplateRow> {
        self.filtered.read(cx).list().read(cx).rows().to_vec()
    }

    pub fn form(&self) -> Option<&Entity<TemplateForm>> {
        self.form.as_ref()
    }

    /// The template that the page is about.
    pub fn shown(&self, cx: &App) -> Option<Template> {
        Some(self.form.as_ref()?.read(cx).template().clone())
    }

    fn report(&self, title: &str, error: &TemplateError, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.report(title, error, cx))
            .ok();
    }

    fn reload(&mut self, window: &Window, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let read = cx.background_spawn(async move { library.all_templates() });
        self.loading = cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| match read {
                Ok(templates) => this.loaded(templates, window, cx),
                Err(error) => {
                    this.report(tr!("The templates could not be read").as_str(), &error, cx)
                }
            })
            .ok();
        });
    }

    fn loaded(&mut self, templates: Vec<Template>, window: &Window, cx: &mut Context<Self>) {
        self.templates = templates;
        let is_there = |id: &String| self.templates.iter().any(|template| template.id == *id);
        let shown = self.shown(cx).map(|template| template.id).filter(is_there);
        let wanted = self.wanted.clone().filter(is_there);
        let first = || self.templates.first().map(|template| template.id.clone());
        match wanted.or(shown.clone()).or_else(first) {
            Some(id) if Some(&id) == shown.as_ref() => {
                self.wanted = None;
                self.refresh(&id, window, cx);
            }
            Some(id) => self.show(&id, window, cx),
            None => {
                self.form = None;
                self.look = None;
                self.is_open = false;
                self._form_events = None;
            }
        }
        self.show_rows(cx);
    }

    /// Shows the text that another program or device wrote, unless the user changed the template
    /// in the meantime.
    fn refresh(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let template = self.templates.iter().find(|template| template.id == *id);
        let (Some(template), Some(form)) = (template.cloned(), self.form.clone()) else {
            return;
        };
        let known = form.read(cx).saved().clone();
        let (library, wanted) = (self.library.clone(), template.clone());
        let read = cx.background_spawn(async move { library.body(&wanted) });
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let Ok(body) = read.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let shown = form.read(cx);
                let is_newer_here = shown.is_unsaved() || *shown.saved() != known;
                if !is_newer_here && Content::of(&template, &body) != known {
                    this.show_form(template, &body, window, cx);
                }
            })
            .ok();
        });
    }

    /// Shows the form of a template, after what is typed in the last one is saved.
    fn show(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        if self.shown(cx).is_some_and(|shown| shown.id == *id) {
            self.wanted = None;
            return;
        }
        let Some(template) = self.templates.iter().find(|template| template.id == *id) else {
            return;
        };
        let template = template.clone();
        self.wanted = Some(template.id.clone());
        let flushed = self.flush(cx);
        let library = self.library.clone();
        self.opening = cx.spawn_in(window, async move |this, cx| {
            if flushed.await == Flushed::Unsaved {
                this.update(cx, |this, _| this.wanted = None).ok();
                return;
            }
            let wanted = template.clone();
            let body = cx
                .background_spawn(async move { library.body(&wanted) })
                .await;
            this.update_in(cx, |this, window, cx| match body {
                Ok(body) => this.show_form(template, &body, window, cx),
                Err(error) => {
                    this.wanted = None;
                    this.report(tr!("The template could not be read").as_str(), &error, cx);
                }
            })
            .ok();
        });
    }

    fn show_form(
        &mut self,
        template: Template,
        body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wanted.take_if(|wanted| *wanted == template.id);
        if template.source == Some(Origin::Team) {
            self.showing = Showing::Look;
        }
        let (library, workspace) = (self.library.clone(), self.workspace.clone());
        let form = cx.new(|cx| TemplateForm::new(template, body, library, workspace, window, cx));
        let events = [
            cx.subscribe_in(&form, window, |this, _, _: &TemplateSaved, window, cx| {
                this.store
                    .update(cx, |store, cx| store.report(TemplatesEvent::Changed, cx));
                this.reload(window, cx);
                this.show_look(window, cx);
                cx.emit(ItemEvent::Changed);
            }),
            cx.subscribe_in(&form, window, |this, _, _: &TemplateLeft, window, cx| {
                this.showing = Showing::Look;
                this.show_look(window, cx);
                window.focus(&this.filtered.focus_handle(cx), cx);
                cx.notify();
            }),
        ];
        self._form_events = Some(events);
        self.form = Some(form);
        self.look = None;
        self.show_look(window, cx);
        self.show_rows(cx);
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    /// Reads how a note from the template would start now.
    fn show_look(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let (template, body) = (form.read(cx).edited(cx), form.read(cx).body(cx));
        let library = self.library.clone();
        let read = cx.background_spawn(async move {
            let request = NoteRequest::default();
            let preview = library.preview_body(&template, &body, &request, &Zoned::now());
            (template.name, preview)
        });
        self.looking = cx.spawn_in(window, async move |this, cx| {
            let (name, preview) = read.await;
            this.update_in(cx, |this, window, cx| {
                this.look = match preview {
                    Ok(preview) => {
                        let folder = preview.path.parent().filter(|folder| !folder.is_root());
                        let folder = folder.map_or(tr!("The vault folder").into(), |folder| {
                            SharedString::from(folder.to_string())
                        });
                        let file_name = title(&preview.path).to_owned();
                        let note = |cx: &mut Context<NoteLook>, window: &mut Window| {
                            NoteLook::new(name, &preview.content, window, cx)
                        };
                        Some(Look {
                            note: cx.new(|cx| note(cx, window)),
                            folder,
                            file_name: file_name.into(),
                        })
                    }
                    Err(error) => {
                        log::debug!("a template has no preview: {error}");
                        None
                    }
                };
                cx.notify();
            })
            .ok();
        });
    }

    fn show_rows(&self, cx: &mut Context<Self>) {
        let query = self.filtered.read(cx).query(cx);
        let shown = self.shown(cx).map(|template| template.id);
        let groups = group_templates(&self.templates, &query, false, true);
        let rows = groups.into_iter().flat_map(|group| {
            let templates = group.templates.into_iter();
            let templates = templates.map(|template| TemplateRow::Template {
                id: template.id.clone(),
                name: template.name.clone().into(),
                is_shown: Some(&template.id) == shown.as_ref(),
            });
            let templates: Vec<_> = templates.collect();
            std::iter::once(TemplateRow::Title(group.label.into())).chain(templates)
        });
        let rows: Vec<_> = rows.collect();
        let empty_text = match query.is_empty() {
            true => tr!("No templates yet"),
            false => tr!("No template has this name"),
        };
        let list = self.filtered.read(cx).list().clone();
        list.update(cx, |list, cx| list.set_rows(rows, empty_text, cx));
        cx.notify();
    }

    /// Runs a change of the library and reads the templates again.
    fn change<R: Send + 'static>(
        &mut self,
        failure: Text,
        action: impl FnOnce(&Library) -> Result<R, TemplateError> + Send + 'static,
        window: &Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        let flushed = self.flush(cx);
        let library = self.library.clone();
        cx.spawn_in(window, async move |this, cx| {
            if flushed.await == Flushed::Unsaved {
                return;
            }
            let changed = cx.background_spawn(async move { action(&library) }).await;
            this.update_in(cx, |this, window, cx| match changed {
                Ok(result) => {
                    done(this, result, cx);
                    this.store
                        .update(cx, |store, cx| store.report(TemplatesEvent::Changed, cx));
                    this.reload(window, cx);
                }
                Err(error) => this.report(failure.as_str(), &error, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn duplicate(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(template) = self.shown(cx) else {
            return;
        };
        let copy = move |library: &Library| library.duplicate(&template.id, &Zoned::now());
        let failure = tr!("The template was not copied");
        self.change(failure, copy, window, cx, |this, copy, _| {
            this.wanted = Some(copy.id);
        });
    }

    pub fn delete(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(template) = self.shown(cx) else {
            return;
        };
        let delete = move |library: &Library| library.delete(&template.id);
        let failure = tr!("The template was not deleted");
        self.change(failure, delete, window, cx, |this, (template, body), cx| {
            this.form = None;
            let page = cx.weak_entity();
            let toast = Toast::new(
                ToastKind::Success,
                tr!("Deleted “{name}”", name = template.name),
            );
            let toast = toast.action(tr!("Undo"), move |window, cx| {
                let (template, body) = (template.clone(), body.clone());
                page.update(cx, |page, cx| page.restore(template, body, window, cx))
                    .ok();
            });
            this.workspace
                .update(cx, |workspace, cx| workspace.show_toast(toast, cx))
                .ok();
        });
    }

    /// Brings back a template that [`Self::delete`] took away.
    pub fn restore(
        &mut self,
        template: Template,
        body: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let id = template.id.clone();
        let restore = move |library: &Library| library.restore(&template, &body);
        let failure = tr!("The template did not come back");
        self.change(failure, restore, window, cx, |this, (), _| {
            this.wanted = Some(id);
        });
    }

    fn use_shown(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (flushed, page) = (self.flush(cx), cx.entity());
        let workspace = self.workspace.clone();
        cx.spawn_in(window, async move |_, cx| {
            if flushed.await == Flushed::Unsaved {
                return;
            }
            workspace
                .update_in(cx, |workspace, window, cx| {
                    if let Some(template) = page.read(cx).shown(cx) {
                        actions::new_note(template, workspace, window, cx);
                    }
                })
                .ok();
        })
        .detach();
    }

    fn is_narrow(&self, window: &Window) -> bool {
        self.width > Pixels::ZERO && self.width < TWO_COLUMNS.to_pixels(window.rem_size())
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.showing = Showing::Text;
        if let Some(form) = &self.form {
            window.focus(&form.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn new_template(&self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    actions::new_template(workspace, window, cx);
                })
                .ok();
        });
    }

    fn render_list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let new = Button::new("new", tr!("New"))
            .icon(IconName::Plus)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| this.new_template(window, cx)));
        let title = div()
            .id("templates-title")
            .flex_1()
            .min_w_0()
            .truncate()
            .pl(rems_from_px(8.))
            .text_size(rems_from_px(20.))
            .font_weight(FontWeight::MEDIUM)
            .role(Role::Heading)
            .child(tr!("Templates").as_str());
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .px(rems_from_px(16.))
            .pt(rems_from_px(12.))
            .child(div().flex().items_center().child(title).child(new))
            .child(div().flex_1().min_h_0().child(self.filtered.clone()))
    }

    fn render_more(&self, is_team: bool, cx: &Context<Self>) -> Popover {
        let share = Commands::get(SHARE_TEMPLATE, cx).map(|command| command.action().boxed_clone());
        let page = cx.weak_entity();
        let more = Button::icon_only("more", IconName::MoreHorizontal, tr!("More Actions"));
        Popover::menu(more, move |menu, _, _| {
            let (copied, deleted) = (page.clone(), page.clone());
            let share = share.as_ref().map(|action| {
                MenuItem::action(tr!("Share…"), action.boxed_clone()).icon(IconName::User)
            });
            let menu = menu.item(
                MenuItem::new(tr!("Duplicate"), move |window, cx| {
                    copied
                        .update(cx, |page, cx| page.duplicate(window, cx))
                        .ok();
                })
                .icon(IconName::Copy),
            );
            let menu = share.into_iter().fold(menu, ui::Menu::item);
            if is_team {
                return menu;
            }
            menu.separator().item(
                MenuItem::new(tr!("Delete"), move |window, cx| {
                    deleted.update(cx, |page, cx| page.delete(window, cx)).ok();
                })
                .icon(IconName::Trash)
                .destructive(),
            )
        })
    }

    fn render_look(&self, template: &Template, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_team = template.source == Some(Origin::Team);
        let use_it = Button::new("use", tr!("Use"))
            .on_click(cx.listener(|this, _, window, cx| this.use_shown(window, cx)));
        let edit = (!is_team).then(|| {
            Button::new("edit", tr!("Edit"))
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)))
        });
        let description = template.description.clone().map(|description| {
            div()
                .text_color(theme.colors.text_secondary)
                .child(description)
        });
        let names = div()
            .flex_1()
            .min_w(rems_from_px(200.))
            .child(
                div()
                    .id("template-name")
                    .text_size(rems_from_px(26.))
                    .line_height(relative(1.25))
                    .font_weight(FontWeight::MEDIUM)
                    .role(Role::Heading)
                    .child(template.name.clone()),
            )
            .children(description);
        let buttons = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .pt(rems_from_px(4.))
            .child(use_it)
            .children(edit.map(|edit| {
                div()
                    .debug_selector(|| "template-edit".to_owned())
                    .child(edit)
            }))
            .child(self.render_more(is_team, cx));
        let header = div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(rems_from_px(12.))
            .child(names)
            .child(buttons);
        let look = self.look.as_ref();
        let facts = look.into_iter().flat_map(|look| {
            [
                fact(tr!("Notes go to"), look.folder.clone()),
                fact(tr!("Named"), look.file_name.clone()),
            ]
        });
        let used = match is_team {
            true => team_origin(template).into(),
            false => last_use(template),
        };
        let facts = div()
            .flex()
            .flex_wrap()
            .gap_x(rems_from_px(20.))
            .gap_y(rems_from_px(4.))
            .children(facts)
            .child(
                Label::new(used)
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary),
            );
        let card = look.map(|look| {
            div()
                .p(rems_from_px(24.))
                .rounded(theme.metrics.card_radius)
                .border_1()
                .border_color(theme.colors.border)
                .flex()
                .flex_col()
                .gap(rems_from_px(12.))
                .child(
                    Label::new(tr!("A new note starts like this"))
                        .size(LabelSize::Small)
                        .weight(FontWeight::MEDIUM)
                        .tone(Tone::Secondary),
                )
                .child(look.note.clone())
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .child(header)
            .child(facts)
            .children(card)
    }

    fn render_side(
        &self,
        is_narrow: bool,
        template: Option<&Template>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(template) = template else {
            let new = Button::new("first", tr!("New Template"))
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(|this, _, window, cx| this.new_template(window, cx)));
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(rems_from_px(14.))
                .p(rems_from_px(20.))
                .text_center()
                .child(
                    Label::new(tr!(
                        "A template is how a new note starts, such as for a meeting."
                    ))
                    .tone(Tone::Secondary),
                )
                .child(new)
                .into_any_element();
        };
        let back = is_narrow.then(|| {
            let back = Button::new("templates-back", tr!("Templates"))
                .variant(ButtonVariant::Ghost)
                .icon(IconName::ChevronLeft)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.is_open = false;
                    cx.notify();
                }));
            div().flex().pb(rems_from_px(12.)).child(back)
        });
        div()
            .id("template-look")
            .size_full()
            .overflow_y_scroll()
            .px(rems_from_px(if is_narrow { 20. } else { 56. }))
            .pt(rems_from_px(if is_narrow { 12. } else { 44. }))
            .pb(rems_from_px(40.))
            .child(
                div()
                    .w_full()
                    .max_w(LOOK_WIDTH)
                    .mx_auto()
                    .children(back)
                    .child(self.render_look(template, cx)),
            )
            .into_any_element()
    }
}

fn fact(name: Text, value: SharedString) -> impl IntoElement {
    let small = |label: Label| label.size(LabelSize::Small);
    div()
        .flex()
        .gap(rems_from_px(4.))
        .child(small(Label::new(name).tone(Tone::Secondary)))
        .child(small(Label::new(value).weight(FontWeight::MEDIUM)))
}

fn last_use(template: &Template) -> SharedString {
    let time = template.last_used_at.as_deref();
    let time = time.and_then(|time| time.parse::<Timestamp>().ok());
    match time {
        Some(time) => {
            let day = time.to_zoned(TimeZone::system());
            let day = long_date(day.month().unsigned_abs(), day.day().unsigned_abs());
            tr!("Last used on {day}").into()
        }
        None => tr!("Not used yet").into(),
    }
}

/// Whether another program or another device changed the templates.
fn changes_templates(event: &OpenVaultEvent) -> bool {
    let OpenVaultEvent::Vault(event) = event else {
        return false;
    };
    let (VaultEvent::ConfigChanged(paths), Ok(folder)) = (&**event, VaultPath::parse(FOLDER))
    else {
        return false;
    };
    paths.iter().any(|path| path.is_within(&folder))
}

/// Who shares a template of the team, which only its owner changes.
fn team_origin(template: &Template) -> String {
    let remote = template.remote.as_ref();
    let owner = remote.and_then(|remote| remote.shared_by.as_deref());
    let group = remote.and_then(|remote| remote.group.as_deref());
    let origin = match (owner, group) {
        (Some(owner), Some(group)) => tr!("Shared by {owner} with {group}"),
        (Some(owner), None) => tr!("Shared by {owner}"),
        (None, Some(group)) => tr!("Shared with {group}"),
        (None, None) => tr!("Shared with your team").to_string(),
    };
    tr!("{origin}. Duplicate it to change it.")
}

impl EventEmitter<ItemEvent> for TemplatesPage {}

impl Focusable for TemplatesPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.filtered.focus_handle(cx)
    }
}

impl Item for TemplatesPage {
    fn title(&self, _: &App) -> SharedString {
        tr!("Templates").into()
    }

    fn activated(&mut self, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.report(TemplatesEvent::Listed, cx));
    }

    fn state(&self, cx: &App) -> Value {
        json!({ "templateId": self.shown(cx).map(|template| template.id) })
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        let form = self.form.as_ref();
        form.is_some_and(|form| form.read(cx).is_unsaved())
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        match &self.form {
            Some(form) => form.update(cx, |form, cx| form.flush(cx)),
            None => Task::ready(Flushed::Saved),
        }
    }
}

impl Render for TemplatesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_narrow = self.is_narrow(window);
        let shown = self.shown(cx);
        let this = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                this.update(cx, |this, cx| {
                    if this.width != bounds.size.width {
                        this.width = bounds.size.width;
                        cx.notify();
                    }
                })
                .ok();
            },
            |_, (), _, _| {},
        );
        let page = div()
            .relative()
            .size_full()
            .flex()
            .child(measure.absolute().inset_0());
        if let (Showing::Text, Some(form)) = (self.showing, &self.form) {
            form.update(cx, |form, _| form.set_narrow(is_narrow));
            return page.child(form.clone());
        }
        let shows_list = !is_narrow || !self.is_open;
        let shows_side = !is_narrow || self.is_open;
        let border = cx.theme().colors.border;
        page.children(shows_list.then(|| {
            div()
                .h_full()
                .map(|column| match is_narrow {
                    true => column.w_full(),
                    false => column
                        .flex_none()
                        .w(LIST_WIDTH)
                        .border_r_1()
                        .border_color(border),
                })
                .child(self.render_list(cx))
        }))
        .children(shows_side.then(|| {
            let side = self.render_side(is_narrow, shown.as_ref(), cx);
            div().flex_1().min_w_0().h_full().child(side)
        }))
    }
}
