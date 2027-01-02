use std::rc::Rc;

use editor::{Decoration, DecorationSet, Editor, Widget, actions as editor_actions};
use gpui::{
    AnyElement, App, AppContext, Context, Display, Div, Empty, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, Window, div, prelude::FluentBuilder, px, size,
};
use language::tr;
use markdown_ui::NoteMode;
use properties::{
    NoteSource, PropertyMap, PropertyType, ResolvedProperty, Timestamp, Value, ValueEdit,
    is_note_icon, observe_lists, observe_properties, property_link, system_value,
    visible_properties,
};
use property_ui::{
    DefinitionEditor, PropertyEditError, ValueCell, ValueContext, edit_property, property_icon,
    property_name, type_icon,
};
use theme::Hook;
use ui::{
    Button, ButtonVariant, CELL_PADDING, ContextMenu, ControlSize, Icon, IconName, IconSize, Label,
    LabelSize, Menu, MenuItem, Popover, ThemeContext, ThemeFont, Tone, rems_from_px,
};
use workspace::{Commands, NoteView, OpenVault, ShownNote, Workspace};

use crate::{ShownCards, add_property::choosable_types};

pub(crate) const KEY_CONTEXT: &str = "NoteProperties";
const NAME_WIDTH: f32 = 160.;
const ROW_HEIGHT: f32 = 28.;
const ROW_SIZE: ControlSize = ControlSize::Small;
const RADIUS: f32 = 18.;
/// What the frontmatter as text has beside its line.
const BLOCK_PADDING: f32 = 14.;
/// The room between the edge of the card, which is in line with the note, and its rows.
const ROWS_INSET: f32 = 8.;

/// The properties of one shown note, above its text.
pub struct PropertiesCard {
    note: ShownNote,
    context: ValueContext,
    cards: Entity<ShownCards>,
    /// A place right before the control that gets the focus from outside the card: the value of a
    /// property, or the first control.
    entry: FocusHandle,
    entry_key: Option<String>,
    /// The properties of the note, or why its frontmatter cannot be read.
    properties: Result<PropertyMap, SharedString>,
    /// Properties that show without a value.
    expected: Vec<ResolvedProperty>,
    /// Why the last change was not made.
    problem: Option<SharedString>,
    /// The offset of the line that the card is above.
    place: Option<usize>,
    _subscriptions: [Subscription; 4],
}

impl Focusable for PropertiesCard {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.entry.clone()
    }
}

impl PropertiesCard {
    pub(crate) fn attach(note: ShownNote, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let context = ValueContext::of(&note.vault, cx);
        let cards = ShownCards::of(&note.vault, cx);
        let card = cx.new(|cx| Self::new(note, context, cards.clone(), window, cx));
        cards.update(cx, |cards, _| cards.add_card(card.downgrade()));
        card
    }

    fn new(
        note: ShownNote,
        context: ValueContext,
        cards: Entity<ShownCards>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entry = cx.focus_handle().tab_stop(false);
        let subscriptions = [
            cx.on_focus(&entry, window, |_, window, cx| window.focus_next(cx)),
            cx.observe(&note.preview, |this, _, cx| this.follow(cx)),
            cx.observe(&context.properties, |this, _, cx| this.place(cx)),
            cx.observe(&cards, |this, _, cx| this.place(cx)),
        ];
        let mut this = Self {
            note,
            context,
            cards,
            entry,
            entry_key: None,
            properties: Ok(PropertyMap::default()),
            expected: Vec::new(),
            problem: None,
            place: None,
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    /// The card of the note that the active tab shows.
    pub fn active(workspace: &Workspace, cx: &mut App) -> Option<Entity<Self>> {
        let note = workspace.pane().read(cx).shown_note(cx)?;
        Self::of(&note, workspace.vault(), cx)
    }

    /// The card in one view of a note.
    pub fn of(
        note: &Entity<NoteView>,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let editor = note.read(cx).editor().clone();
        let cards = ShownCards::of(vault, cx).read(cx);
        let mut cards = cards.cards();
        cards.find(|card| *card.read(cx).editor(cx) == editor)
    }

    /// Shows these properties also while the note has no value for them.
    pub fn set_expected(&mut self, properties: Vec<ResolvedProperty>, cx: &mut Context<Self>) {
        if self.expected != properties {
            self.expected = properties;
            self.place(cx);
        }
    }

    /// Puts the focus in the card of the note that the active tab shows. Values change only in Live
    /// Preview, so the note goes back to it.
    pub(crate) fn enter_active(
        workspace: &Workspace,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(note) = workspace.pane().read(cx).shown_note(cx) {
            note.update(cx, |note, cx| note.set_mode(NoteMode::LivePreview, cx));
        }
        if let Some(card) = Self::active(workspace, cx) {
            card.update(cx, |card, cx| card.enter(key, window, cx));
        }
    }

    fn editor<'a>(&self, cx: &'a App) -> &'a Entity<Editor> {
        self.note.preview.read(cx).editor()
    }

    /// Reads the note again. While a large one is being parsed, the last properties stay.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let preview = self.note.preview.read(cx);
        if let Some(document) = preview.document() {
            let read = document.frontmatter().map(PropertyMap::from_frontmatter);
            let properties = read.unwrap_or_else(|| Ok(PropertyMap::default()));
            self.properties = properties.map_err(|error| error.to_string().into());
        }
        self.place(cx);
    }

    /// Puts the card above the first line that shows, or takes it away.
    fn place(&mut self, cx: &mut Context<Self>) {
        let shows = match &self.properties {
            Ok(_) => self.shows_source(cx) || !self.visible(cx).is_empty(),
            Err(_) => true,
        };
        let editor = self.editor(cx).clone();
        let place = shows.then(|| editor.read(cx).text_start());
        cx.notify();
        if place.is_none() && self.place.is_none() {
            return;
        }
        self.place = place;
        // The card holds the editor, so the editor must not hold the card.
        let card = cx.weak_entity();
        editor.update(cx, |editor, cx| {
            let decorations = place.map(|offset| {
                let key = ("properties", card.entity_id());
                let widget = Widget::new(key, move |_, _, _| match card.upgrade() {
                    Some(card) => card.into_any_element(),
                    None => Empty.into_any_element(),
                });
                let widget = widget.estimated_size(size(px(0.), px(ROW_HEIGHT * 4.)));
                Decoration::block_above(offset, widget)
            });
            let text = editor.snapshot().clone();
            match DecorationSet::new(&text, decorations) {
                Ok(decorations) => editor.set_decorations(self.note.layer, decorations, cx),
                Err(error) => log::error!("the properties have no place: {error}"),
            }
        });
    }

    fn shows_source(&self, cx: &App) -> bool {
        self.note.preview.read(cx).shows_frontmatter()
    }

    fn values(&self) -> Option<&PropertyMap> {
        self.properties.as_ref().ok()
    }

    /// The properties with a row: those of the vault that this note has, then its own.
    fn visible(&self, cx: &App) -> Vec<ResolvedProperty> {
        let Some(values) = self.values() else {
            return Vec::new();
        };
        let schema = self.context.properties.read(cx).schema();
        let defined = schema.properties().iter().cloned();
        let mut known: Vec<_> = defined.map(ResolvedProperty::Defined).collect();
        let mut own = observe_properties(values, schema);
        own.extend(observe_lists(values, schema));
        own.sort_by_key(|property| values.keys().position(|key| key == property.key()));
        known.extend(own);
        for expected in &self.expected {
            if !known.iter().any(|known| known.key() == expected.key()) {
                known.push(expected.clone());
            }
        }
        let (cards, path) = (self.cards.read(cx), self.note.document.read(cx).path());
        known.retain(|property| !is_note_icon(property.key(), values));
        visible_properties(&known, values, &self.source(cx), |key| {
            cards.is_revealed(path, key) || self.expected.iter().any(|it| it.key() == key)
        })
    }

    /// What the vault knows about the file, for a note whose text does not say it.
    fn source(&self, cx: &App) -> NoteSource {
        let files = self.note.vault.read(cx).files();
        let entry = files.entry(self.note.document.read(cx).path());
        let made = entry
            .and_then(|entry| entry.stamp()?.made())
            .and_then(|made| jiff::Timestamp::try_from(made).ok());
        NoteSource {
            created_at: made.map(|made| Timestamp::from(made).to_string()),
            ..NoteSource::default()
        }
    }

    fn is_folded(&self, cx: &App) -> bool {
        let path = self.note.document.read(cx).path();
        self.cards.read(cx).is_folded(path)
    }

    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        self.set_folded(!self.is_folded(cx), cx);
    }

    fn set_folded(&mut self, is_folded: bool, cx: &mut Context<Self>) {
        if is_folded != self.is_folded(cx) {
            let path = self.note.document.read(cx).path().clone();
            self.cards
                .update(cx, |cards, cx| cards.set_folded(&path, is_folded, cx));
        }
    }

    /// Shows the frontmatter in the note, or the rows again.
    pub(crate) fn toggle_source(&mut self, cx: &mut Context<Self>) {
        if self.editor(cx).read(cx).is_source() {
            return;
        }
        self.note.preview.update(cx, |preview, cx| {
            preview.set_shows_frontmatter(!preview.shows_frontmatter(), cx);
        });
    }

    /// Gives the focus to the value of a property, or to the first control. `tab` goes on from
    /// there, and `escape` goes back to the text.
    fn enter(&mut self, key: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_folded(false, cx);
        self.entry_key = key.map(str::to_owned);
        window.focus(&self.entry, cx);
        cx.notify();
    }

    fn entry(&self) -> impl IntoElement + use<> {
        div().track_focus(&self.entry)
    }

    fn edit(&mut self, property: ResolvedProperty, edit: ValueEdit, cx: &mut Context<Self>) {
        let path = self.note.document.read(cx).path().clone();
        let edited = edit_property(&self.note.vault, path, property, edit, cx);
        self.show_problem_of(edited, cx);
    }

    fn show_problem_of(&self, change: Task<Result<(), PropertyEditError>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let problem = change.await.err();
            this.update(cx, |this, cx| {
                this.problem = problem.map(|error| error.to_string().into());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_kind(
        &mut self,
        property: &ResolvedProperty,
        kind: PropertyType,
        cx: &mut Context<Self>,
    ) {
        let properties = self.context.properties.clone();
        let changed =
            properties.update(cx, |properties, cx| properties.set_kind(property, kind, cx));
        self.show_problem_of(changed, cx);
    }

    /// Takes the property out of this note. The vault still knows it.
    fn remove(&mut self, property: ResolvedProperty, cx: &mut Context<Self>) {
        let path = self.note.document.read(cx).path().clone();
        self.cards
            .update(cx, |cards, cx| cards.hide(&path, property.key(), cx));
        self.edit(property, ValueEdit::Set(Value::Null), cx);
    }

    fn reveal(&self, key: &str, cx: &mut Context<Self>) {
        let path = self.note.document.read(cx).path().clone();
        self.cards
            .update(cx, |cards, cx| cards.reveal(&path, key, cx));
    }

    fn folded(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let title = Button::new("properties", tr!("Properties"))
            .icon(IconName::ChevronRight)
            .variant(ButtonVariant::Ghost)
            .in_cell()
            .size(ROW_SIZE)
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        div()
            .flex()
            .mx(-CELL_PADDING)
            .text_color(cx.theme().colors.text_muted)
            .child(title)
    }

    fn name(
        &self,
        index: usize,
        property: &ResolvedProperty,
        is_reading: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let properties = self.context.properties.clone();
        let icon = property_icon(property, properties.read(cx).types());
        let icon = Icon::new(icon)
            .size(IconSize::Small)
            .color(cx.theme().colors.text_muted);
        let name = Label::new(property_name(property).to_owned());
        let look = div().text_color(cx.theme().colors.text_secondary);
        let look = cx
            .theme()
            .refine_pointed(look, Hook::NotePropertyName)
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems_from_px(7.))
            .child(icon)
            .child(div().min_w_0().truncate().child(name));
        if is_reading || !DefinitionEditor::can_edit(property) {
            let place = div().min_w_0().px(CELL_PADDING);
            return place.child(look).into_any_element();
        }
        let label = tr!("Settings of {property}", property = property_name(property));
        let trigger = Button::content(("name", index), label, look)
            .in_cell()
            .size(ROW_SIZE);
        let (card, property) = (cx.weak_entity(), property.clone());
        Popover::new(trigger, move |window, cx| {
            let (removed, shown) = (card.clone(), card.clone());
            let (property, properties) = (property.clone(), properties.clone());
            cx.new(|cx| {
                DefinitionEditor::new(property.clone(), properties, window, cx)
                    .on_remove(move |cx| {
                        removed
                            .update(cx, |card, cx| card.remove(property.clone(), cx))
                            .ok();
                    })
                    .on_duplicate(move |key, cx| {
                        shown.update(cx, |card, cx| card.reveal(key, cx)).ok();
                    })
            })
        })
        .fills_width()
        .compact()
        .into_any_element()
    }

    fn type_choices(&self, property: &ResolvedProperty, cx: &Context<Self>) -> Vec<TypeChoice> {
        let types = self.context.properties.read(cx).types();
        let choices = choosable_types(types).map(|kind| {
            let (card, property, chosen) = (cx.weak_entity(), property.clone(), kind.clone());
            let name = types.info(&kind).map_or("", |info| info.display_name);
            TypeChoice {
                name: name.to_owned().into(),
                icon: type_icon(&kind, types),
                is_current: property.kind() == kind,
                choose: Rc::new(move |cx| {
                    card.update(cx, |card, cx| card.set_kind(&property, chosen.clone(), cx))
                        .ok();
                }),
            }
        });
        choices.collect()
    }

    fn value(&self, property: &ResolvedProperty, cx: &App) -> Option<Value> {
        let current = self.values()?.get(property.key());
        let source = self.source(cx);
        let value = system_value(&property.kind(), current, &source);
        value.map(std::borrow::Cow::into_owned)
    }

    fn row(
        &self,
        index: usize,
        property: ResolvedProperty,
        is_reading: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let this = cx.weak_entity();
        let current = {
            let (this, property) = (this.clone(), property.clone());
            move |cx: &App| this.upgrade()?.read(cx).value(&property, cx)
        };
        let id = ("value", index);
        let cell = ValueCell::new(id, property.clone(), self.context.clone(), current);
        let cell = cell.size(ROW_SIZE);
        let (workspace, document) = (self.note.workspace.clone(), self.note.document.clone());
        let note = document.read(cx).path().clone();
        let cell = cell.on_open(note, move |link, window, cx| {
            let (from, workspace) = (document.read(cx).path().clone(), workspace.clone());
            window.defer(cx, move |window, cx| {
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.open_link(from, link, window, cx);
                    })
                    .ok();
            });
        });
        let cell = match is_reading {
            true => cell,
            false => {
                let (this, property) = (this.clone(), property.clone());
                let (vault, document) = (self.note.vault.clone(), self.note.document.clone());
                cell.on_edit(move |edit, cx| {
                    let property = property.clone();
                    if let Some(this) = this.upgrade() {
                        return this.update(cx, |this, cx| this.edit(property, edit, cx));
                    }
                    // What was typed is also kept when the tab closes with the field still open.
                    let path = document.read(cx).path().clone();
                    let edited = edit_property(&vault, path, property, edit, cx);
                    cx.spawn(async move |_| {
                        if let Err(error) = edited.await {
                            log::error!("a property was not saved as its note closed: {error}");
                        }
                    })
                    .detach();
                })
            }
        };
        let base = property.base(self.context.properties.read(cx).types());
        let text = self
            .value(&property, cx)
            .map(|value| value.to_text().into_owned());
        let link = text.as_deref().and_then(|text| property_link(base, text));
        let open = link.map(|link| {
            Button::icon_only(("open", index), IconName::ExternalLink, tr!("Open Link"))
                .size(ControlSize::Small)
                .on_click(move |_, _, cx| cx.open_url(&link))
        });
        let name = self.name(index, &property, is_reading, cx);
        let is_entry = self.entry_key.as_deref() == Some(property.key());
        let has_type = !is_reading && DefinitionEditor::can_edit(&property);
        let types = if has_type {
            self.type_choices(&property, cx)
        } else {
            Vec::new()
        };
        ContextMenu::new(("row", index), move |menu, _, _| {
            row_menu(menu, &this, &property, text.as_deref(), &types, is_reading)
        })
        .relative()
        .flex()
        .items_start()
        .child(
            cell_place()
                .flex_none()
                .min_h(ROW_SIZE.height(cx.theme()))
                .w(rems_from_px(NAME_WIDTH))
                .child(name),
        )
        .when(is_entry, |row| row.child(self.entry()))
        .child(
            cx.theme()
                .refine_pointed(cell_place(), Hook::NotePropertyValue)
                .flex_1()
                .min_w_0()
                .min_h(ROW_SIZE.height(cx.theme()))
                .child(div().flex_1().min_w_0().child(cell)),
        )
        .children(open.map(|open| {
            let place = cell_place().flex_none();
            place.min_h(ROW_SIZE.height(cx.theme())).child(open)
        }))
        .into_any_element()
    }

    fn rows(&self, is_reading: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let visible = self.visible(cx).into_iter().enumerate();
        let rows = visible.map(|(index, property)| self.row(index, property, is_reading, cx));
        block(cx)
            .p(rems_from_px(ROWS_INSET))
            .flex()
            .flex_col()
            .gap(rems_from_px(2.))
            .children(rows.collect::<Vec<_>>())
    }

    /// What stands below the rows while the note takes changes.
    fn footer(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let add = Button::new("add", tr!("Add a Property"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .in_cell()
            .size(ROW_SIZE);
        let add = match Commands::get("properties.add", cx) {
            Some(command) => add.action(command.action().boxed_clone()),
            None => add.disabled(true),
        };
        let fold = Button::icon_only("fold", IconName::ChevronUp, tr!("Fold Properties"))
            .size(ROW_SIZE)
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        div()
            .flex()
            .justify_between()
            .text_color(cx.theme().colors.text_muted)
            .px(rems_from_px(ROWS_INSET))
            .child(add)
            .child(fold)
    }

    /// What shows above the frontmatter while it is text.
    fn source_note(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let row = div()
            .flex()
            .items_center()
            .gap(rems_from_px(10.))
            .px(rems_from_px(BLOCK_PADDING))
            .py(rems_from_px(8.));
        if let Err(error) = &self.properties {
            let text = tr!("These properties cannot be read: {error}");
            let text = Label::new(text).size(LabelSize::Small).tone(Tone::Error);
            return Some(row.child(text).into_any_element());
        }
        if !self.shows_source(cx) {
            return None;
        }
        let done = Button::new("done", tr!("Done"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_source(cx)));
        let text = Label::new(tr!("Properties as text")).tone(Tone::Muted);
        Some(
            row.justify_between()
                .child(text)
                .child(done)
                .into_any_element(),
        )
    }
}

/// The card that the properties are on.
fn block(cx: &App) -> Div {
    let theme = cx.theme();
    let block = div()
        .rounded(rems_from_px(RADIUS))
        .bg(theme.colors.background_secondary);
    theme.refine(block, Hook::NotePropertiesCard)
}

fn cell_place() -> Div {
    div().flex().items_center()
}

/// A type in the menu of a property.
struct TypeChoice {
    name: SharedString,
    icon: IconName,
    is_current: bool,
    choose: Rc<dyn Fn(&mut App)>,
}

fn add_type_choices(menu: Menu, choices: &[TypeChoice]) -> Menu {
    choices.iter().fold(menu, |menu, choice| {
        let choose = choice.choose.clone();
        let item = MenuItem::new(choice.name.clone(), move |_, cx| choose(cx));
        menu.item(item.icon(choice.icon).checked(choice.is_current))
    })
}

fn row_menu(
    menu: Menu,
    card: &gpui::WeakEntity<PropertiesCard>,
    property: &ResolvedProperty,
    text: Option<&str>,
    types: &[TypeChoice],
    is_reading: bool,
) -> Menu {
    let menu = match types {
        [] => menu,
        types => menu.submenu(tr!("Property Type"), None, |menu| {
            add_type_choices(menu, types)
        }),
    };
    let menu = match text.filter(|text| !text.is_empty()) {
        Some(text) => {
            let text = text.to_owned();
            menu.item(
                MenuItem::new(tr!("Copy Value"), move |_, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                })
                .icon(IconName::Copy),
            )
        }
        None => menu,
    };
    let source = {
        let card = card.clone();
        MenuItem::new(tr!("Show Properties as Text"), move |_, cx| {
            card.update(cx, |card, cx| card.toggle_source(cx)).ok();
        })
    };
    let fold = {
        let card = card.clone();
        MenuItem::new(tr!("Fold Properties"), move |_, cx| {
            card.update(cx, |card, cx| card.toggle(cx)).ok();
        })
    };
    let menu = menu.item(fold).item(source);
    if is_reading {
        return menu;
    }
    let (card, property) = (card.clone(), property.clone());
    let remove = MenuItem::new(tr!("Remove from Note"), move |_, cx| {
        card.update(cx, |card, cx| card.remove(property.clone(), cx))
            .ok();
    });
    menu.separator()
        .item(remove.icon(IconName::Trash).destructive())
}

impl Render for PropertiesCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor(cx).clone();
        let is_reading = !editor.read(cx).accepts_typing();
        let theme = cx.theme();
        let card = div()
            .id("note-properties")
            .debug_selector(|| "note-properties".into())
            .key_context(KEY_CONTEXT)
            .block_mouse_except_scroll()
            .cursor_default()
            .w_full()
            .pb(rems_from_px(32.))
            .theme_font(&theme.fonts.ui)
            .text_size(theme.metrics.font_size)
            .line_height(theme.fonts.ui_line_height)
            .text_color(theme.colors.text);
        if let Some(note) = self.source_note(cx) {
            return card.child(block(cx).child(note));
        }
        let hook = theme.hook(Hook::NotePropertiesCard);
        if hook.is_some_and(|hook| hook.rest.display == Some(Display::None)) {
            return card.hidden();
        }
        let is_folded = self.is_folded(cx);
        let problem = self.problem.clone();
        let problem = problem.map(|text| Label::new(text).size(LabelSize::Small).tone(Tone::Error));
        let (undo, redo) = (editor.clone(), editor);
        card.on_action(move |_: &editor_actions::Undo, _, cx| {
            undo.update(cx, |editor, cx| editor.undo(cx));
        })
        .on_action(move |_: &editor_actions::Redo, _, cx| {
            redo.update(cx, |editor, cx| editor.redo(cx));
        })
        .flex()
        .flex_col()
        .gap(rems_from_px(4.))
        .when(self.entry_key.is_none(), |card| card.child(self.entry()))
        .child(div().flex().flex_col().gap(rems_from_px(2.)).map(|card| {
            match is_folded {
                true => card.child(self.folded(cx)),
                false => card
                    .child(self.rows(is_reading, cx))
                    .when(!is_reading, |card| card.child(self.footer(cx))),
            }
        }))
        .children(problem)
    }
}
