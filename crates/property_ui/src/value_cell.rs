use std::rc::Rc;

use date_picker::{DateEditor, today};
use gpui::{
    App, AppContext, ElementId, Entity, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div,
};
use language::tr;
use live_index::LiveIndex;
use markdown::Date;
use markdown_ui::OpenLink;
use properties::{
    BaseType, PropertyDefinition, PropertyId, ResolvedProperty, Value, ValueEdit, read_draft,
    tag_list, value_list,
};
use tags_ui::{TagName, VaultTags};
use ui::{Button, CELL_PADDING, Checkbox, ControlSize, IconName, Popover, ThemeContext};
use vault::VaultPath;
use workspace::OpenVault;

use crate::{
    VaultProperties,
    choice_list::{Choice, ChoiceList},
    look::{Chip, option_color, property_name},
    text_editor::TextEditor,
    value_list::ValueList,
    value_view::{ValueRoom, nothing, value_view},
};

/// What the values of a vault are read with.
#[derive(Clone)]
pub struct ValueContext {
    pub properties: Entity<VaultProperties>,
    pub tags: Entity<VaultTags>,
    pub index: Entity<LiveIndex>,
}

impl ValueContext {
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Self {
        Self {
            properties: VaultProperties::of(vault, cx),
            tags: VaultTags::of(vault, cx),
            index: LiveIndex::of(vault, cx),
        }
    }
}

pub(crate) type Current = Rc<dyn Fn(&App) -> Option<Value>>;
pub(crate) type OnEdit = Rc<dyn Fn(ValueEdit, &mut App)>;

type OnOpen = Rc<dyn Fn(OpenLink, &mut Window, &mut App)>;

/// Opens the links in the values of a note.
#[derive(Clone)]
pub(crate) struct LinkOpener {
    pub from: VaultPath,
    pub open: OnOpen,
}

/// The value of a property, and the control that changes it: a checkbox, or a button that opens a
/// field, a list or a month.
#[derive(IntoElement)]
pub struct ValueCell {
    id: ElementId,
    property: ResolvedProperty,
    context: ValueContext,
    room: ValueRoom,
    size: ControlSize,
    empty_text: Option<SharedString>,
    only_known: bool,
    current: Current,
    on_edit: Option<OnEdit>,
    on_open: Option<LinkOpener>,
}

impl ValueCell {
    /// `current` finds the value each time it is needed, because a list stays open while the user
    /// changes the value.
    pub fn new(
        id: impl Into<ElementId>,
        property: ResolvedProperty,
        context: ValueContext,
        current: impl Fn(&App) -> Option<Value> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            property,
            context,
            room: ValueRoom::default(),
            size: ControlSize::default(),
            empty_text: None,
            only_known: false,
            current: Rc::new(current),
            on_edit: None,
            on_open: None,
        }
    }

    pub fn room(mut self, room: ValueRoom) -> Self {
        self.room = room;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// What a value that can change shows while it is not there.
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = Some(text.into());
        self
    }

    /// Lets the user choose one of the options, tags and people that there are, for a filter.
    pub fn only_known(mut self) -> Self {
        self.only_known = true;
        self
    }

    /// Without it the value is only shown, as it is for one that only the app writes.
    pub fn on_edit(mut self, on_edit: impl Fn(ValueEdit, &mut App) + 'static) -> Self {
        self.on_edit = Some(Rc::new(on_edit));
        self
    }

    /// Makes the links in a list of values open, and show a preview of their notes. The values are
    /// those of the note `from`.
    pub fn on_open(
        mut self,
        from: VaultPath,
        on_open: impl Fn(OpenLink, &mut Window, &mut App) + 'static,
    ) -> Self {
        let open = Rc::new(on_open);
        self.on_open = Some(LinkOpener { from, open });
        self
    }
}

#[derive(Clone, PartialEq, Eq)]
enum OptionKey {
    Known(SharedString),
    New(SharedString),
}

fn is_match(label: &str, query: &str) -> bool {
    label.to_lowercase().contains(&query.to_lowercase())
}

fn creates(query: &str) -> Choice<OptionKey> {
    let label = tr!("Create “{query}”");
    Choice {
        icon: Some(IconName::Plus),
        ..Choice::new(OptionKey::New(query.to_owned().into()), label)
    }
}

impl RenderOnce for ValueCell {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if matches!(self.property, ResolvedProperty::List { .. }) {
            let list = ValueList {
                id: self.id,
                name: property_name(&self.property).to_owned().into(),
                current: self.current,
                on_edit: self.on_edit,
                on_open: self.on_open,
                room: self.room,
                size: self.size,
            };
            return list.into_any_element();
        }
        let value = (self.current)(cx);
        let properties = self.context.properties.read(cx);
        let info = self.property.info(properties.types());
        let editable = info.filter(|info| !info.read_only);
        let has_members = !properties.authors().members.is_empty();
        let (Some(on_edit), Some(info)) = (self.on_edit.clone(), editable) else {
            return div()
                .flex()
                .items_center()
                .min_h(self.size.height(cx.theme()))
                .px(CELL_PADDING)
                .text_color(cx.theme().colors.text)
                .child(value_view(
                    &self.property,
                    value.as_ref(),
                    self.room,
                    &self.context,
                    cx,
                ))
                .into_any_element();
        };
        let base = info.base;
        if base == BaseType::Checkbox {
            let is_on = value == Some(Value::Bool(true));
            let label = SharedString::from(property_name(&self.property).to_owned());
            return div()
                .flex()
                .items_center()
                .min_h(self.size.height(cx.theme()))
                .px(CELL_PADDING)
                .child(Checkbox::new(self.id, label, is_on).hide_label().on_toggle(
                    move |is_on, _, cx| {
                        on_edit(ValueEdit::Set(Value::Bool(is_on)), cx);
                    },
                ))
                .into_any_element();
        }
        let view = match self.empty_text.clone().filter(|_| value.is_none()) {
            Some(text) => nothing(text, cx),
            None => {
                let value =
                    value_view(&self.property, value.as_ref(), self.room, &self.context, cx);
                let color = cx.theme().colors.text;
                div()
                    .min_w_0()
                    .text_color(color)
                    .child(value)
                    .into_any_element()
            }
        };
        let label = property_name(&self.property).to_owned();
        let trigger = Button::content(self.id.clone(), label, view)
            .in_cell()
            .size(self.size);
        let popover = match (base, self.property.definition()) {
            (BaseType::Select, Some(definition)) => self.options(trigger, definition, on_edit),
            (BaseType::Tags, _) => self.tags(trigger, on_edit),
            (BaseType::Person, _) if has_members => self.people(trigger, on_edit),
            (BaseType::Date, _) => match today() {
                Some(today) => self.date(trigger, today, on_edit),
                None => self.text(trigger, on_edit),
            },
            _ => self.text(trigger, on_edit),
        };
        match self.room {
            ValueRoom::Line => popover.fills_width().into_any_element(),
            _ => popover.into_any_element(),
        }
    }
}

impl ValueCell {
    fn options(
        &self,
        trigger: Button,
        definition: &PropertyDefinition,
        on_edit: OnEdit,
    ) -> Popover {
        let id = definition.id.clone();
        let (context, current) = (self.context.clone(), self.current.clone());
        let can_create = !self.only_known;
        let is_many = can_create && definition.multiple == Some(true);
        Popover::new(trigger, move |window, cx| {
            let find = find_options(id.clone(), can_create, context.clone(), current.clone());
            let on_edit = on_edit.clone();
            let choose = move |key: &OptionKey, _: &mut Window, cx: &mut App| {
                let edit = match key {
                    OptionKey::Known(option) => ValueEdit::Choose(option.to_string()),
                    OptionKey::New(name) => ValueEdit::ChooseNew(name.to_string()),
                };
                on_edit(edit, cx);
            };
            cx.new(|cx| {
                ChoiceList::new(tr!("Find or create an option"), find, choose, window, cx)
                    .empty_text(tr!("Type a name to make the first option"))
                    .stays_open(is_many)
            })
        })
        .compact()
    }

    fn tags(&self, trigger: Button, on_edit: OnEdit) -> Popover {
        let (context, current) = (self.context.clone(), self.current.clone());
        let can_create = !self.only_known;
        Popover::new(trigger, move |window, cx| {
            let find = find_tags(can_create, context.clone(), current.clone());
            let on_edit = on_edit.clone();
            let choose = move |key: &OptionKey, _: &mut Window, cx: &mut App| {
                let (OptionKey::Known(tag) | OptionKey::New(tag)) = key;
                on_edit(ValueEdit::Choose(tag.to_string()), cx);
            };
            cx.new(|cx| {
                ChoiceList::new(tr!("Find or create a tag"), find, choose, window, cx)
                    .empty_text(tr!("A tag starts with a letter and has no spaces"))
                    .stays_open(can_create)
            })
        })
        .compact()
    }

    fn people(&self, trigger: Button, on_edit: OnEdit) -> Popover {
        let (context, current) = (self.context.clone(), self.current.clone());
        let definition = self.property.definition();
        let is_many = definition.is_some_and(|it| it.multiple == Some(true));
        let is_many = is_many && !self.only_known;
        Popover::new(trigger, move |window, cx| {
            let (properties, selected) = (context.properties.clone(), current.clone());
            let find = move |query: &str, cx: &App| {
                let value = selected(cx);
                let members = &properties.read(cx).authors().members;
                let members = members
                    .iter()
                    .filter(|member| is_match(&member.label, query));
                let choices = members.map(|member| Choice {
                    is_on: is_selected(value.as_ref(), &member.id),
                    detail: member.email.clone().unwrap_or_default().into(),
                    ..Choice::new(member.id.clone(), member.label.clone())
                });
                choices.collect()
            };
            let on_edit = on_edit.clone();
            let choose = move |person: &String, _: &mut Window, cx: &mut App| {
                on_edit(ValueEdit::Choose(person.clone()), cx);
            };
            cx.new(|cx| {
                ChoiceList::new(tr!("Find a person"), find, choose, window, cx).stays_open(is_many)
            })
        })
        .compact()
    }

    fn date(&self, trigger: Button, today: Date, on_edit: OnEdit) -> Popover {
        let current = self.current.clone();
        Popover::new(trigger, move |_, cx| {
            let value = current(cx);
            let date = value.and_then(|value| Date::parse(value.to_text().get(..10)?));
            let on_edit = on_edit.clone();
            let commit = move |date: Option<Date>, cx: &mut App| {
                let value = date.map_or(Value::Null, |date| Value::String(date.to_string()));
                on_edit(ValueEdit::Set(value), cx);
            };
            cx.new(|cx| DateEditor::new(date, today, commit, cx))
        })
    }

    fn text(&self, trigger: Button, on_edit: OnEdit) -> Popover {
        let (property, current) = (self.property.clone(), self.current.clone());
        let properties = self.context.properties.clone();
        Popover::new(trigger, move |window, cx| {
            let text = current(cx).map(|value| value.to_text().into_owned());
            let (kind, properties) = (property.kind(), properties.clone());
            let check = move |draft: &str, cx: &App| {
                let read = read_draft(&kind, properties.read(cx).types(), draft);
                read.err().map(|error| error.to_string().into())
            };
            let on_edit = on_edit.clone();
            let commit = move |text, cx: &mut App| on_edit(ValueEdit::Draft(text), cx);
            let name = property_name(&property).to_owned();
            let text = text.unwrap_or_default();
            cx.new(|cx| TextEditor::new(name, text, check, commit, window, cx))
        })
        .compact()
    }
}

fn is_selected(value: Option<&Value>, item: &str) -> bool {
    value_list(value)
        .iter()
        .any(|value| value.to_text() == item)
}

fn find_options(
    id: PropertyId,
    can_create: bool,
    context: ValueContext,
    current: Current,
) -> impl Fn(&str, &App) -> Vec<Choice<OptionKey>> {
    move |query, cx| {
        let properties = context.properties.read(cx);
        let Some(definition) = properties.schema().by_id(&id) else {
            return Vec::new();
        };
        let value = current(cx);
        let options = properties.sorted_options(definition).into_iter();
        let options = options.filter(|option| is_match(option.label.as_str(), query));
        let choices = options.map(|option| {
            let label = SharedString::from(option.label.to_string());
            let color = option_color(option.color, cx.theme());
            Choice {
                chip: Some(Chip::new(label.clone(), Some(color))),
                is_on: is_selected(value.as_ref(), option.id.as_str()),
                ..Choice::new(OptionKey::Known(option.id.to_string().into()), label)
            }
        });
        let mut choices: Vec<_> = choices.collect();
        let mut labels = definition.options().iter().map(|option| &option.label);
        let is_known = labels.any(|label| label.as_str().to_lowercase() == query.to_lowercase());
        if can_create && !query.is_empty() && !is_known {
            choices.push(creates(query));
        }
        choices
    }
}

fn find_tags(
    can_create: bool,
    context: ValueContext,
    current: Current,
) -> impl Fn(&str, &App) -> Vec<Choice<OptionKey>> {
    move |query, cx| {
        let query = query.trim_start_matches('#');
        let listed = tag_list(current(cx).as_ref());
        let is_listed = |tag: &str| {
            let mut listed = listed.iter();
            listed.any(|listed| listed.to_lowercase() == tag.to_lowercase())
        };
        let colors = context.tags.read(cx);
        let choice = |tag: &str, detail: String| Choice {
            chip: Some(Chip::tag(tag.to_owned(), colors.color(&tag.to_lowercase()))),
            is_on: is_listed(tag),
            detail: detail.into(),
            ..Choice::new(OptionKey::Known(tag.to_owned().into()), tag.to_owned())
        };
        let snapshot = context.index.read(cx).snapshot();
        let used = snapshot.into_iter().flat_map(|notes| notes.tags());
        let used = used.filter(|(tag, _)| !is_listed(tag) && is_match(tag, query));
        let mut used: Vec<_> = used.collect();
        used.sort_by_key(|(_, notes)| std::cmp::Reverse(*notes));
        let own = listed.iter().filter(|tag| is_match(tag, query));
        let mut choices: Vec<_> = own.map(|tag| choice(tag, String::new())).collect();
        choices.extend(
            used.iter()
                .map(|(tag, notes)| choice(tag, notes.to_string())),
        );
        let is_known = is_listed(query) || used.iter().any(|(tag, _)| *tag == query.to_lowercase());
        if can_create && TagName::parse(query).is_ok() && !is_known {
            choices.push(creates(query));
        }
        choices
    }
}
