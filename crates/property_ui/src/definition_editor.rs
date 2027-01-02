use std::{fmt::Display, rc::Rc};

use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Rems, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div,
    prelude::FluentBuilder,
};
use language::{Text, tr};
use properties::{
    BaseType, Color, Factory, Label as Name, NewProperty, OptionId, OptionSort, PropertyDefinition,
    PropertyId, ResolvedProperty, SchemaError,
};
use ui::{
    Alert, AlertButton, Button, ButtonRole, CELL_PADDING, ControlSize, Icon, IconName, IconSize,
    KeepTyped, Label, LabelSize, Menu, MenuItem, Popover, Separator, Switch, TextField,
    TextFieldEvent, ThemeContext, Tone, css_color, pick_color, rems_from_px, show_alert,
};

use crate::{
    PropertyEditError, VaultProperties, VaultSchemaError,
    look::{color_dot, color_name, option_color, property_icon, property_name, type_icon},
};

const WIDTH: f32 = 240.;
/// For the line around the first and the last field, which the scroll area would cut.
const FOCUS_ROOM: Rems = rems_from_px(2.);
/// Five options and a half, which shows that there are more.
const MOST_OPTIONS_HEIGHT: f32 = 154.;

struct OptionField {
    id: OptionId,
    field: Entity<TextField>,
    _events: Subscription,
}

type OnRemove = Rc<dyn Fn(&mut App)>;
type OnDuplicate = Rc<dyn Fn(&str, &mut App)>;

/// Something that the place of the editor does with the property, such as sorting by it.
struct Command {
    icon: IconName,
    label: Text,
    is_on: bool,
    run: Rc<dyn Fn(&mut App)>,
}

/// The name, the type and the options of a property, for a [`ui::Popover`].
///
/// A property that only notes have gets a definition with its first change.
pub struct DefinitionEditor {
    property: ResolvedProperty,
    /// Nothing while only notes have the property.
    id: Option<PropertyId>,
    is_defining: bool,
    on_remove: Option<OnRemove>,
    on_duplicate: Option<OnDuplicate>,
    commands: Vec<Command>,
    properties: Entity<VaultProperties>,
    name: Entity<TextField>,
    options: Vec<OptionField>,
    problem: Option<SharedString>,
    _name_events: Subscription,
}

impl EventEmitter<DismissEvent> for DefinitionEditor {}

/// The names that the user typed and that are not saved.
#[derive(Clone, Default)]
struct Typed {
    name: Option<Name>,
    options: Vec<(OptionId, Name)>,
}

impl Typed {
    fn apply(&self, definition: &mut PropertyDefinition) {
        if let Some(name) = &self.name {
            definition.name = name.clone();
        }
        for option in definition.options.iter_mut().flatten() {
            let mut typed = self.options.iter();
            if let Some((_, label)) = typed.find(|(id, _)| *id == option.id) {
                option.label = label.clone();
            }
        }
    }
}

/// Tells when to keep what the user typed.
fn keeps_text(event: &TextFieldEvent) -> bool {
    matches!(event, TextFieldEvent::Submitted | TextFieldEvent::Blurred)
}

impl DefinitionEditor {
    /// Tells whether a property has a name and a type that the user can change.
    pub fn can_edit(property: &ResolvedProperty) -> bool {
        !matches!(
            property,
            ResolvedProperty::Tags | ResolvedProperty::List { .. }
        )
    }

    pub fn new(
        property: ResolvedProperty,
        properties: Entity<VaultProperties>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut field = TextField::new(tr!("Name"), window, cx).size(ControlSize::Small);
            field.set_text(property_name(&property), cx);
            field
        });
        let events = cx.subscribe(&name, |this, _, event, cx| {
            if keeps_text(event) {
                this.keep_typed(cx);
            }
        });
        cx.observe_in(&properties, window, |this, _, window, cx| {
            this.follow(window, cx);
        })
        .detach();
        cx.on_release(|this, cx| {
            let Some(typed) = this.typed(cx) else {
                return;
            };
            let change = this.change_to(typed, cx);
            cx.spawn(async move |_| {
                if let Err(error) = change.await {
                    log::warn!("the property keeps its old names: {error}");
                }
            })
            .detach();
        })
        .detach();
        let mut this = Self {
            id: property
                .definition()
                .map(|definition| definition.id.clone()),
            property,
            is_defining: false,
            on_remove: None,
            on_duplicate: None,
            commands: Vec::new(),
            properties,
            name,
            options: Vec::new(),
            problem: None,
            _name_events: events,
        };
        this.follow(window, cx);
        this
    }

    /// Offers to take the property out of the note where the editor opened.
    pub fn on_remove(mut self, on_remove: impl Fn(&mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(on_remove));
        self
    }

    /// `on_duplicate` gets the key of each copy that the user makes.
    pub fn on_duplicate(mut self, on_duplicate: impl Fn(&str, &mut App) + 'static) -> Self {
        self.on_duplicate = Some(Rc::new(on_duplicate));
        self
    }

    /// Offers something else to do, which closes the editor. A command that is on has a check mark.
    pub fn command(
        mut self,
        icon: IconName,
        label: Text,
        is_on: bool,
        run: impl Fn(&mut App) + 'static,
    ) -> Self {
        self.commands.push(Command {
            icon,
            label,
            is_on,
            run: Rc::new(run),
        });
        self
    }

    fn definition<'a>(&self, cx: &'a App) -> Option<&'a PropertyDefinition> {
        let schema = self.properties.read(cx).schema();
        schema.by_id(self.id.as_ref()?).map(|it| &**it)
    }

    /// Takes what changed in the schema, and closes when the definition is gone.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let schema = self.properties.read(cx).schema();
        let defined = match &self.id {
            Some(id) => schema.by_id(id),
            None => schema.get(self.property.key()),
        };
        match defined.cloned() {
            Some(definition) => {
                self.id = Some(definition.id.clone());
                self.property = ResolvedProperty::Defined(definition);
                self.follow_options(window, cx);
            }
            None if self.id.is_some() => cx.emit(DismissEvent),
            None => {}
        }
    }

    /// Makes a field for each new option and forgets those of removed ones.
    fn follow_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(definition) = self.definition(cx) else {
            return;
        };
        let options = self.properties.read(cx).sorted_options(definition);
        let options: Vec<_> = options.into_iter().cloned().collect();
        let mut fields = std::mem::take(&mut self.options);
        for option in options {
            let known = fields.iter().position(|field| field.id == option.id);
            let field = match known {
                Some(index) => fields.swap_remove(index),
                None => {
                    let field = cx.new(|cx| {
                        let field = TextField::new(tr!("Name of the option"), window, cx);
                        let mut field = field.size(ControlSize::Mini);
                        field.set_text(option.label.as_str(), cx);
                        field
                    });
                    let events = cx.subscribe(&field, |this, _, event, cx| {
                        if keeps_text(event) {
                            this.keep_typed(cx);
                        }
                    });
                    OptionField {
                        id: option.id,
                        field,
                        _events: events,
                    }
                }
            };
            self.options.push(field);
        }
        cx.notify();
    }

    /// Empty names do not count.
    fn typed(&self, cx: &App) -> Option<Typed> {
        let definition = self.definition(cx);
        if definition.is_none() && (self.id.is_some() || self.is_defining) {
            return None;
        }
        let text = |field: &Entity<TextField>| Name::parse(&field.read(cx).text(cx)).ok();
        let name = text(&self.name).filter(|name| name.as_str() != self.property.name());
        let options = self.options.iter().filter_map(|field| {
            let option = definition?.option(field.id.as_str())?;
            let label = text(&field.field).filter(|label| *label != option.label)?;
            Some((field.id.clone(), label))
        });
        let options: Vec<_> = options.collect();
        (name.is_some() || !options.is_empty()).then_some(Typed { name, options })
    }

    fn change_to(&self, typed: Typed, cx: &mut App) -> Task<Result<(), PropertyEditError>> {
        let Some(id) = self.id.clone() else {
            return self.define(typed.name, cx);
        };
        let change = self.properties.update(cx, |properties, cx| {
            properties.change_property(id, move |definition, _| typed.apply(definition), cx)
        });
        cx.spawn(async move |_| Ok(change.await?))
    }

    /// Gives a property that only notes have a definition with this name.
    fn define(&self, name: Option<Name>, cx: &mut App) -> Task<Result<(), PropertyEditError>> {
        let (key, kind) = (Name::parse(self.property.key()), self.property.kind());
        let (Some(name), Ok(key)) = (name, key) else {
            return Task::ready(Ok(()));
        };
        let new = NewProperty {
            name,
            kind,
            key: Some(key),
        };
        let defined = self
            .properties
            .update(cx, |properties, cx| properties.define(new, cx));
        cx.spawn(async move |_| Ok(defined.await.map(drop)?))
    }

    fn keep_typed(&mut self, cx: &mut Context<Self>) {
        if let Some(typed) = self.typed(cx) {
            self.is_defining = self.id.is_none();
            let change = self.change_to(typed, cx);
            self.show_problem_of(change, cx);
        }
    }

    fn change(
        &mut self,
        edit: impl Fn(&mut PropertyDefinition, &mut Factory<'_>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let change = self.properties.update(cx, |properties, cx| {
            properties.change_property(id, edit, cx)
        });
        self.show_problem_of(change, cx);
    }

    fn show_problem_of<E: Display + 'static>(
        &self,
        change: Task<Result<(), E>>,
        cx: &Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let problem = change.await.err().map(|error| error.to_string());
            let shown = this.update(cx, |this, cx| {
                this.is_defining = false;
                this.problem = problem.clone().map(SharedString::from);
                cx.notify();
            });
            if let (Err(_), Some(problem)) = (shown, problem) {
                log::error!("a property was not changed: {problem}");
            }
        })
        .detach();
    }

    fn duplicate(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let copied = self.properties.update(cx, |properties, cx| {
            properties.change(
                move |schema, types, factory| {
                    let missing = || SchemaError::MissingProperty(id.clone());
                    let definition = schema.by_id(&id).ok_or_else(missing)?;
                    let copy = definition.duplicate(schema, factory);
                    let key = copy.key.to_string();
                    schema.add(copy, types)?;
                    Ok(key)
                },
                cx,
            )
        });
        let on_duplicate = self.on_duplicate.clone();
        let copied = cx.spawn(async move |_, cx| {
            let key = copied.await?;
            if let Some(on_duplicate) = on_duplicate {
                cx.update(|cx| on_duplicate(&key, cx));
            }
            Ok::<_, VaultSchemaError>(())
        });
        self.show_problem_of(copied, cx);
        cx.emit(DismissEvent);
    }

    /// Asks first. The alert may close the popup, so nothing here depends on this view.
    fn delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(definition), Some(id)) = (self.definition(cx), self.id.clone()) else {
            return;
        };
        let button = |label: Text, role| AlertButton {
            label: label.into(),
            role,
        };
        let alert = Alert {
            title: tr!("Delete the property “{name}”?", name = definition.name).into(),
            message: tr!("Notes keep their values. This cannot be undone.").into(),
            buttons: vec![
                button(tr!("Delete"), ButtonRole::Destructive),
                button(tr!("Cancel"), ButtonRole::Cancel),
            ],
        };
        let answer = show_alert(&alert, window, cx);
        let properties = self.properties.clone();
        cx.spawn(async move |_, cx| {
            if answer.await != Some(0) {
                return;
            }
            let removed = properties.update(cx, |properties, cx| {
                properties.change(move |schema, _, _| Ok(schema.remove(&id)), cx)
            });
            if let Err(error) = removed.await {
                log::error!("the property was not deleted: {error}");
            }
        })
        .detach();
    }
}

/// What stands in a row of the editor.
fn row(icon: IconName, label: impl Into<SharedString>, end: impl IntoElement, cx: &App) -> Div {
    let icon = Icon::new(icon)
        .size(IconSize::Small)
        .color(cx.theme().colors.text_secondary);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(rems_from_px(8.))
        .text_color(cx.theme().colors.text)
        .child(icon)
        .child(div().flex_1().min_w_0().child(Label::new(label)))
        .child(end)
}

/// A row that opens a menu, and the choice that the menu shows as made.
fn choice_row(
    id: &'static str,
    icon: IconName,
    label: Text,
    chosen: impl Into<SharedString>,
    menu: impl Fn(Menu) -> Menu + 'static,
    cx: &App,
) -> Popover {
    let chosen = chosen.into();
    let mark = Icon::new(IconName::ChevronRight)
        .size(IconSize::XSmall)
        .color(cx.theme().colors.text_muted);
    let end = div()
        .flex()
        .items_center()
        .gap(rems_from_px(4.))
        .child(Label::new(chosen.clone()).tone(Tone::Muted))
        .child(mark);
    let face = row(icon, label, end, cx);
    let trigger = Button::content(id, format!("{label}, {chosen}"), face)
        .in_cell()
        .size(ControlSize::Small);
    Popover::menu(trigger, move |choices, _, _| menu(choices))
}

impl DefinitionEditor {
    fn type_setting(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let types = self.properties.read(cx).types().clone();
        let (this, current) = (cx.weak_entity(), self.property.kind());
        let chosen = types.info(&current).map_or("", |info| info.display_name);
        let chosen = SharedString::from(chosen.to_owned());
        let menu = move |menu: Menu| {
            types.iter().fold(menu, |menu, (kind, info)| {
                let (this, chosen) = (this.clone(), kind.clone());
                let choose = move |_: &mut Window, cx: &mut App| {
                    let kind = chosen.clone();
                    this.update(cx, |this, cx| {
                        let property = this.property.clone();
                        let change = this.properties.update(cx, |properties, cx| {
                            properties.set_kind(&property, kind, cx)
                        });
                        this.show_problem_of(change, cx);
                    })
                    .ok();
                };
                let item = MenuItem::new(info.display_name.to_owned(), choose);
                menu.item(item.icon(type_icon(&kind, &types)).checked(kind == current))
            })
        };
        choice_row("type", IconName::Repeat, tr!("Type"), chosen, menu, cx)
    }

    fn switch(
        id: &'static str,
        icon: IconName,
        label: Text,
        is_on: bool,
        set: fn(&mut PropertyDefinition, Option<bool>),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let switch = Switch::new(id, label, is_on)
            .size(ControlSize::Mini)
            .hide_label()
            .on_toggle(move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.change(move |it, _| set(it, is_on.then_some(true)), cx);
                })
                .ok();
            });
        div()
            .flex()
            .items_center()
            .h(cx.theme().metrics.control_height_small)
            .px(CELL_PADDING)
            .child(row(icon, label, switch, cx))
    }

    fn sort_setting(sort: OptionSort, cx: &Context<Self>) -> impl IntoElement + use<> {
        const SORTS: [(OptionSort, Text); 2] = [
            (OptionSort::Manual, tr!("Manual")),
            (OptionSort::Alphabetical, tr!("Alphabetical")),
        ];
        let this = cx.weak_entity();
        let chosen = SORTS.iter().find(|(known, _)| *known == sort);
        let chosen = chosen.map_or("", |(_, name)| name.as_str());
        let menu = move |menu: Menu| {
            SORTS.into_iter().fold(menu, |menu, (known, name)| {
                let this = this.clone();
                let item = MenuItem::new(name, move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.change(move |it, _| it.option_sort = Some(known), cx);
                    })
                    .ok();
                });
                menu.item(item.checked(known == sort))
            })
        };
        let label = tr!("Sort Options, {chosen}");
        let trigger = Button::icon_only("sort", IconName::ArrowDownUp, label);
        Popover::menu(trigger.size(ControlSize::Mini), move |choices, _, _| {
            menu(choices)
        })
        .without_arrow()
    }

    fn option_row(
        &self,
        index: usize,
        definition: &PropertyDefinition,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let field = self.options.get(index)?;
        let option = definition.option(field.id.as_str())?;
        let (this, id, current) = (cx.weak_entity(), field.id.clone(), option.color);
        let dot = color_dot(option_color(current, cx.theme()));
        let label = tr!("Color of {label}", label = option.label);
        let start = css::Color {
            alpha: 1.,
            ..css_color(option_color(current, cx.theme()))
        };
        let (properties, property) = (self.properties.downgrade(), self.id.clone()?);
        let name = SharedString::from(label.clone());
        let trigger = Button::content(("color", index), label, dot).size(ControlSize::Mini);
        let colors = Popover::menu(trigger, move |menu: Menu, _, _| {
            let menu = Color::NAMED.into_iter().fold(menu, |menu, color| {
                let (this, id) = (this.clone(), id.clone());
                let choose = move |_: &mut Window, cx: &mut App| {
                    let id = id.clone();
                    this.update(cx, |this, cx| {
                        this.change(move |it, _| set_color(it, &id, color), cx);
                    })
                    .ok();
                };
                let item = MenuItem::new(color_name(color), choose);
                menu.item(item.checked(color == current))
            });
            let (properties, property, option) = (properties.clone(), property.clone(), id.clone());
            let name = name.clone();
            let custom = MenuItem::new(tr!("Custom Color…"), move |window, cx| {
                choose_color(
                    name.clone(),
                    start,
                    &properties,
                    (&property, &option),
                    window,
                    cx,
                );
            });
            menu.separator()
                .item(custom.checked(matches!(current, Color::Custom(_))))
        });
        let id = field.id.clone();
        let label = tr!("Delete {label}", label = option.label);
        let delete = Button::icon_only(("delete", index), IconName::Close, label)
            .size(ControlSize::Mini)
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                this.change(move |it, _| it.remove_option(&id), cx);
            }));
        let row = div()
            .flex()
            .items_center()
            .gap(rems_from_px(4.))
            .child(div().w(rems_from_px(28.)).flex_none().child(colors))
            .child(div().flex_1().min_w_0().child(field.field.clone()))
            .child(delete);
        Some(row.into_any_element())
    }

    fn options(
        &self,
        definition: &PropertyDefinition,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let add = Button::icon_only("add-option", IconName::Plus, tr!("Add Option"))
            .size(ControlSize::Mini)
            .on_click(cx.listener(|this, _, _, cx| {
                match Name::parse(tr!("New option").as_str()) {
                    Ok(name) => {
                        this.change(
                            move |it, factory| {
                                it.add_option(name.clone(), None, factory);
                            },
                            cx,
                        );
                    }
                    Err(error) => log::error!("{error}"),
                };
            }));
        let rows =
            (0..self.options.len()).filter_map(|index| self.option_row(index, definition, cx));
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .pl(CELL_PADDING)
                    .child(
                        div().flex_1().child(
                            Label::new(tr!("Options"))
                                .size(LabelSize::Small)
                                .tone(Tone::Muted),
                        ),
                    )
                    .child(Self::sort_setting(
                        definition.option_sort.unwrap_or_default(),
                        cx,
                    ))
                    .child(add),
            )
            .child(
                div()
                    .id("options")
                    .max_h(rems_from_px(MOST_OPTIONS_HEIGHT))
                    .overflow_y_scroll()
                    .py(FOCUS_ROOM)
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(4.))
                    .children(rows),
            )
    }

    fn actions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let action = |id: &'static str, icon, label: Text| {
            Button::content(id, label, row(icon, label, div(), cx))
                .in_cell()
                .size(ControlSize::Small)
        };
        let is_defined = self.id.is_some();
        let duplicate = is_defined.then(|| {
            action("duplicate", IconName::Copy, tr!("Duplicate Property"))
                .on_click(cx.listener(|this, _, _, cx| this.duplicate(cx)))
        });
        let remove = self.on_remove.clone().map(|on_remove| {
            action("remove", IconName::Minus, tr!("Remove from Note")).on_click(cx.listener(
                move |_, _, _, cx| {
                    on_remove(cx);
                    cx.emit(DismissEvent);
                },
            ))
        });
        let delete = is_defined.then(|| {
            action("delete", IconName::Trash, tr!("Delete Property…"))
                .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx)))
        });
        div()
            .flex()
            .flex_col()
            .children([duplicate, remove, delete].into_iter().flatten())
    }

    fn command_rows(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let rows = self.commands.iter().enumerate().map(|(index, command)| {
            let check = command.is_on.then(|| {
                Icon::new(IconName::Check)
                    .size(IconSize::XSmall)
                    .color(cx.theme().colors.accent)
            });
            let face = row(command.icon, command.label, div().children(check), cx);
            let run = command.run.clone();
            Button::content(("command", index), command.label, face)
                .in_cell()
                .size(ControlSize::Small)
                .on_click(cx.listener(move |_, _, _, cx| {
                    run(cx);
                    cx.emit(DismissEvent);
                }))
        });
        div().flex().flex_col().children(rows.collect::<Vec<_>>())
    }

    /// The icon of the type beside the name.
    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let icon = property_icon(&self.property, self.properties.read(cx).types());
        let colors = &cx.theme().colors;
        let icon = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(cx.theme().metrics.control_height_small)
            .rounded(cx.theme().metrics.row_radius)
            .border_1()
            .border_color(colors.border)
            .child(
                Icon::new(icon)
                    .size(IconSize::Small)
                    .color(colors.text_secondary),
            );
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(icon)
            .child(div().flex_1().min_w_0().child(self.name.clone()))
    }
}

/// The panel takes the focus, which closes the editor, so nothing here depends on that view.
fn choose_color(
    label: SharedString,
    start: css::Color,
    properties: &WeakEntity<VaultProperties>,
    (property, option): (&PropertyId, &OptionId),
    window: &mut Window,
    cx: &mut App,
) {
    let (properties, property, option) = (properties.clone(), property.clone(), option.clone());
    let keep = move |color: css::Color, cx: &mut App| {
        let [red, green, blue, _] = color.to_rgba8();
        let option = option.clone();
        let edit = move |definition: &mut PropertyDefinition, _: &mut Factory<'_>| {
            set_color(definition, &option, Color::Custom([red, green, blue]));
        };
        let change = properties.update(cx, |properties, cx| {
            properties.change_property(property.clone(), edit, cx)
        });
        let Ok(change) = change else {
            return;
        };
        cx.spawn(async move |_| {
            if let Err(error) = change.await {
                log::error!("the option keeps its old color: {error}");
            }
        })
        .detach();
    };
    pick_color(label, Some(start), keep, window, cx);
}

fn set_color(definition: &mut PropertyDefinition, id: &OptionId, color: Color) {
    let mut options = definition.options.iter_mut().flatten();
    if let Some(option) = options.find(|option| option.id == *id) {
        option.color = color;
    }
}

impl Focusable for DefinitionEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Render for DefinitionEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let definition = self.definition(cx).cloned();
        let base = self.properties.read(cx).types().base(&self.property.kind());
        let is_select = base == Some(BaseType::Select);
        let can_hold_many = matches!(base, Some(BaseType::Select | BaseType::Person));
        let problem = self.problem.clone();
        let problem = problem.map(|text| Label::new(text).size(LabelSize::Small).tone(Tone::Error));
        let settings = div().flex().flex_col().child(self.type_setting(cx));
        let settings = settings.when_some(definition.as_ref(), |settings, definition| {
            settings
                .when(can_hold_many, |settings| {
                    settings.child(Self::switch(
                        "multiple",
                        IconName::CheckAll,
                        tr!("Allow Several Values"),
                        definition.multiple == Some(true),
                        |it, is_on| it.multiple = is_on,
                        cx,
                    ))
                })
                .child(Self::switch(
                    "hide",
                    IconName::Eye,
                    tr!("Hide When Empty"),
                    definition.hide_when_empty == Some(true),
                    |it, is_on| it.hide_when_empty = is_on,
                    cx,
                ))
        });
        let options = definition.filter(|_| is_select);
        div()
            .on_action(cx.listener(|this, _: &KeepTyped, _, cx| this.keep_typed(cx)))
            .w(rems_from_px(WIDTH))
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(self.header(cx))
            .children(problem)
            .child(settings)
            .when(!self.commands.is_empty(), |editor| {
                editor
                    .child(Separator::horizontal())
                    .child(self.command_rows(cx))
            })
            .when_some(options, |editor, definition| {
                editor
                    .child(Separator::horizontal())
                    .child(self.options(&definition, cx))
            })
            .child(Separator::horizontal())
            .child(self.actions(cx))
    }
}
