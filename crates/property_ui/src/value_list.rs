use gpui::{
    AnyElement, App, AppContext, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use language::tr;
use markdown_ui::{OpenLink, WholeLink};
use properties::{Value, ValueEdit, value_list};
use ui::{Button, CELL_PADDING, ControlSize, IconName, Popover, ThemeContext, hsla, rems_from_px};
use workspace::{HoveredNote, NoteSpot};

use crate::{
    choice_list::{Choice, ChoiceList},
    look::CHIP_HEIGHT,
    value_cell::{Current, LinkOpener, OnEdit},
    value_view::{ValueRoom, nothing},
};

const GROUP: &str = "value-list";

/// The values of a list, each with a button that takes it out, and one that adds more.
#[derive(IntoElement)]
pub(crate) struct ValueList {
    pub id: ElementId,
    pub name: SharedString,
    pub current: Current,
    pub on_edit: Option<OnEdit>,
    pub on_open: Option<LinkOpener>,
    pub room: ValueRoom,
    pub size: ControlSize,
}

impl ValueList {
    fn text(&self, index: usize, text: &str, cx: &App) -> AnyElement {
        let place = div().min_w_0().truncate();
        let link = self.on_open.clone().zip(WholeLink::read(text));
        let Some((LinkOpener { from, open }, link)) = link else {
            return place.child(text.to_owned()).into_any_element();
        };
        let theme = cx.theme();
        let color = hsla(theme.source().tokens.semantic.link.default);
        let focused = theme.colors.fill_selected;
        let target = link.target;
        let note = HoveredNote::Link {
            from,
            target: target.clone(),
        };
        let shown = place
            .id((self.id.clone(), format!("link-{index}")))
            .tab_index(0)
            .role(Role::Link)
            .aria_label(link.label.clone())
            .rounded(rems_from_px(4.))
            .focus_visible(|link| link.bg(focused))
            .cursor_pointer()
            .text_color(color)
            .on_click(move |event, window, cx| {
                let link = OpenLink {
                    target: target.clone(),
                    in_new_tab: event.modifiers().secondary(cx),
                };
                open(link, window, cx);
            })
            .child(link.label);
        NoteSpot::new(note, shown).into_any_element()
    }

    fn chip(&self, index: usize, text: String, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let shown = self.text(index, &text, cx);
        // One line has no room for it. The list of the other button takes values out too.
        let on_edit = self
            .on_edit
            .clone()
            .filter(|_| self.room == ValueRoom::Free);
        let remove = on_edit.map(|on_edit| {
            let id = (self.id.clone(), format!("remove-{index}"));
            Button::icon_only(id, IconName::Close, tr!("Remove {text}"))
                .size(ControlSize::Mini)
                .on_click(move |_, _, cx| on_edit(ValueEdit::Choose(text.clone()), cx))
        });
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(2.))
            .max_w_full()
            .h(rems_from_px(CHIP_HEIGHT))
            .pl(rems_from_px(8.))
            .when(remove.is_none(), |chip| chip.pr(rems_from_px(8.)))
            .rounded_full()
            .bg(theme.colors.fill_quiet_strong)
            .text_color(theme.colors.text)
            .child(shown)
            .children(remove)
    }

    fn add(&self, on_edit: OnEdit) -> Popover {
        let id = (self.id.clone(), "add");
        let trigger = Button::icon_only(id, IconName::Plus, tr!("Add to {name}", name = self.name));
        let current = self.current.clone();
        Popover::new(trigger.size(ControlSize::Mini), move |window, cx| {
            let (current, on_edit) = (current.clone(), on_edit.clone());
            let choose = move |item: &String, _: &mut Window, cx: &mut App| {
                on_edit(ValueEdit::Choose(item.clone()), cx);
            };
            cx.new(|cx| {
                ChoiceList::new(tr!("Add a value"), find_items(current), choose, window, cx)
                    .empty_text(tr!("Type a value to add it"))
                    .stays_open(true)
            })
        })
        .compact()
    }
}

/// What was typed comes first, so that `enter` adds it and does not take out a value like it.
fn find_items(current: Current) -> impl Fn(&str, &App) -> Vec<Choice<String>> {
    move |query, cx| {
        let items = texts(current(cx).as_ref());
        let is_new = !query.is_empty() && !items.iter().any(|item| item == query);
        let new = is_new.then(|| Choice {
            icon: Some(IconName::Plus),
            ..Choice::new(query.to_owned(), tr!("Add “{query}”"))
        });
        let query = query.to_lowercase();
        let known = items.into_iter();
        let known = known.filter(|item| item.to_lowercase().contains(&query));
        let known = known.map(|item| Choice {
            is_on: true,
            ..Choice::new(item.clone(), item)
        });
        new.into_iter().chain(known).collect()
    }
}

fn texts(value: Option<&Value>) -> Vec<String> {
    let items = value_list(value).iter();
    items.map(|item| item.to_text().into_owned()).collect()
}

impl RenderOnce for ValueList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let items = texts((self.current)(cx).as_ref());
        let is_empty = items.is_empty();
        let chips = items.into_iter().enumerate();
        let chips = chips.map(|(index, text)| self.chip(index, text, cx));
        let chips = chips.collect::<Vec<_>>();
        let is_line = self.room == ValueRoom::Line;
        let add = self.on_edit.clone().map(|on_edit| {
            let add = div().flex_none().child(self.add(on_edit));
            add.when(is_line, |add| {
                add.opacity(0.).group_hover(GROUP, |add| add.opacity(1.))
            })
        });
        div()
            .group(GROUP)
            .min_w_0()
            .min_h(self.size.height(cx.theme()))
            .flex()
            .map(|list| match self.room {
                ValueRoom::Free => list.flex_wrap(),
                ValueRoom::Line => list.w_full().overflow_hidden(),
            })
            .items_center()
            .gap(rems_from_px(5.))
            .px(CELL_PADDING)
            .py(rems_from_px(3.))
            .when(is_empty && !is_line, |list| {
                list.child(nothing(tr!("Empty"), cx))
            })
            .children(chips)
            .children(add)
    }
}
