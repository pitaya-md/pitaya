use gpui::{
    App, Context, ElementId, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use language::{Text, tr};
use markdown::Value;
use properties::{
    BaseType, BuiltInType, ResolvedProperty, ValueEdit,
    database::{Filter, FilterOperator, TITLE_KEY},
    read_draft,
};
use property_ui::{ValueCell, ValueRoom, property_name};
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, Popover, ThemeContext, Tone,
    rems_from_px,
};

use crate::{
    open_database::Ready,
    page::{DatabasePage, PAGE_PADDING, page_item},
    toolbar::{Entry, title_property},
};

fn operator_name(operator: FilterOperator, base: BaseType) -> Text {
    let is_number = base == BaseType::Number;
    match operator {
        FilterOperator::Is => tr!("is"),
        FilterOperator::IsNot => tr!("is not"),
        FilterOperator::Contains => tr!("contains"),
        FilterOperator::NotContains => tr!("does not contain"),
        FilterOperator::IsEmpty => tr!("is empty"),
        FilterOperator::IsNotEmpty => tr!("is not empty"),
        FilterOperator::Greater if is_number => tr!("is more than"),
        FilterOperator::Greater => tr!("is after"),
        FilterOperator::GreaterOrEqual if is_number => tr!("is at least"),
        FilterOperator::GreaterOrEqual => tr!("is on or after"),
        FilterOperator::Less if is_number => tr!("is less than"),
        FilterOperator::Less => tr!("is before"),
        FilterOperator::LessOrEqual if is_number => tr!("is at most"),
        FilterOperator::LessOrEqual => tr!("is on or before"),
    }
}

/// The value that follows the day or the user, with its name.
fn moving_value(base: BaseType) -> Option<(&'static str, Text)> {
    match base {
        BaseType::Date => Some(("$today", tr!("Today"))),
        BaseType::Person => Some(("$me", tr!("Me"))),
        _ => None,
    }
}

/// What a filter has after an edit of its value. Choosing the same value again takes it out.
fn edited(
    before: Option<&Value>,
    edit: ValueEdit,
    read: impl Fn(&str) -> Option<Value>,
) -> Option<Value> {
    match edit {
        ValueEdit::Set(Value::Null) => None,
        ValueEdit::Set(value) => Some(value),
        ValueEdit::Choose(item) | ValueEdit::ChooseNew(item) => {
            Some(Value::String(item)).filter(|value| before != Some(value))
        }
        ValueEdit::Draft(text) => read(&text),
    }
}

/// People look for a part of what a list holds, such as the name of a linked note.
pub(crate) fn filtered_as(property: ResolvedProperty) -> ResolvedProperty {
    match property {
        ResolvedProperty::List { key, name } => ResolvedProperty::Observed {
            key,
            name,
            kind: BuiltInType::Text,
        },
        property => property,
    }
}

impl DatabasePage {
    pub(crate) fn filter_bar(&self, ready: &Ready, cx: &Context<Self>) -> impl IntoElement + use<> {
        let filters = ready.view().filters.iter().enumerate();
        let filters: Vec<_> = filters
            .filter_map(|(index, filter)| {
                Some(self.filter(index, filter, ready, cx)?.into_any_element())
            })
            .collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(8.))
            .px(rems_from_px(PAGE_PADDING))
            .pb(rems_from_px(8.))
            .children(filters)
            .child(self.add_filter(ready, cx))
    }

    fn add_filter(&self, ready: &Ready, cx: &Context<Self>) -> Popover {
        let button = Button::new("add-filter", tr!("Add Filter"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small);
        let title = Entry::new(&title_property(), ready);
        let properties = ready.database.properties().iter();
        let properties = properties.map(|property| Entry::new(property, ready));
        let entries: Vec<_> = std::iter::once(title).chain(properties).collect();
        let page = cx.weak_entity();
        Popover::menu(button, move |menu, _, _| {
            entries.iter().fold(menu, |menu, entry| {
                let (key, base) = (entry.key.clone(), entry.base);
                let add = page_item(entry.name.clone(), &page, move |page, _, cx| {
                    let operator = FilterOperator::for_base(base).first();
                    let operator = operator.copied().unwrap_or(FilterOperator::Is);
                    let filter = Filter::new(key.clone(), operator, None);
                    page.change_view(move |view| view.filters.push(filter.clone()), cx);
                });
                menu.item(add.icon(entry.icon))
            })
        })
    }

    fn change_filter(
        &self,
        index: usize,
        edit: impl Fn(&mut Filter) + Send + Sync + 'static,
        cx: &App,
    ) {
        let edit = move |view: &mut properties::database::View| {
            if let Some(filter) = view.filters.iter_mut().nth(index) {
                edit(filter);
            }
        };
        self.change_view(edit, cx);
    }

    /// A filter as a sentence. A property that no note has any more cannot be shown.
    fn filter(
        &self,
        index: usize,
        filter: &Filter,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let title = (filter.key == TITLE_KEY).then(title_property);
        let property = title.or_else(|| ready.database.property(&filter.key).cloned())?;
        let property = filtered_as(property);
        let base = property.base(&ready.database.environment().types);
        let name = property_name(&property).to_owned();
        let needs_value = !matches!(
            filter.operator,
            FilterOperator::IsEmpty | FilterOperator::IsNotEmpty
        );
        let remove = Button::icon_only(
            ("remove-filter", index),
            IconName::Close,
            tr!("Remove Filter for {name}"),
        );
        let remove =
            remove
                .size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let remove = move |view: &mut properties::database::View| {
                        let mut position = 0;
                        view.filters.retain(|_| {
                            position += 1;
                            position != index + 1
                        });
                    };
                    this.change_view(remove, cx);
                }));
        let colors = &cx.theme().colors;
        Some(
            div()
                .flex()
                .items_center()
                .pl(rems_from_px(10.))
                .rounded_full()
                .bg(colors.accent_subtle)
                .text_color(colors.accent_text)
                .child(
                    Label::new(name)
                        .size(LabelSize::Small)
                        .tone(Tone::Secondary),
                )
                .child(self.operator(index, filter.operator, base, cx))
                .when(needs_value, |sentence| {
                    sentence.children(self.filter_value(index, filter, property, base, cx))
                })
                .child(remove),
        )
    }

    fn operator(
        &self,
        index: usize,
        operator: FilterOperator,
        base: BaseType,
        cx: &Context<Self>,
    ) -> Popover {
        let button = Button::new(("operator", index), operator_name(operator, base))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small);
        let page = cx.weak_entity();
        Popover::menu(button, move |menu, _, _| {
            FilterOperator::for_base(base)
                .iter()
                .fold(menu, |menu, known| {
                    let known = *known;
                    let choose =
                        page_item(operator_name(known, base), &page, move |page, _, cx| {
                            page.change_filter(index, move |filter| filter.operator = known, cx);
                        });
                    menu.item(choose.checked(known == operator))
                })
        })
    }

    fn filter_value(
        &self,
        index: usize,
        filter: &Filter,
        property: ResolvedProperty,
        base: BaseType,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut parts = Vec::new();
        let value = filter.value.clone();
        let moving = moving_value(base);
        let is_moving = moving
            .is_some_and(|(token, _)| value.as_ref().is_some_and(|value| value.to_text() == token));
        if !is_moving {
            let (page, before) = (cx.weak_entity(), value.clone());
            let (kind, properties) = (
                property.kind(),
                self.rows.read(cx).context().properties.clone(),
            );
            let on_edit = move |edit, cx: &mut App| {
                let types = properties.read(cx).types();
                let value = edited(before.as_ref(), edit, |text| {
                    read_draft(&kind, types, text).ok().flatten()
                });
                let set = move |page: &mut Self, cx: &mut Context<Self>| {
                    page.change_filter(index, move |filter| filter.value.clone_from(&value), cx);
                };
                page.update(cx, set).ok();
            };
            let id = ElementId::from(("filter-value", index));
            let context = self.rows.read(cx).context().clone();
            let cell = ValueCell::new(id, property, context, move |_| value.clone())
                .room(ValueRoom::Line)
                .empty_text(tr!("Choose…"))
                .only_known()
                .on_edit(on_edit);
            parts.push(cell.into_any_element());
        }
        if let Some((token, name)) = moving {
            let button = Button::new(("moving-value", index), name);
            let set = move |this: &mut Self,
                            _: &gpui::ClickEvent,
                            _: &mut Window,
                            cx: &mut Context<Self>| {
                let value = (!is_moving).then(|| Value::String(token.to_owned()));
                this.change_filter(index, move |filter| filter.value.clone_from(&value), cx);
            };
            let button = button
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .pressed(is_moving)
                .on_click(cx.listener(set));
            parts.push(button.into_any_element());
        }
        parts
    }
}
