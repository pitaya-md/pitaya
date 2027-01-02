use std::ops::RangeInclusive;

use css::Color;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder, px,
};
use language::{Language, Text, tr};
use search::Filter;
use ui::{
    Button, ButtonVariant, ColorWell, ControlSize, Icon, IconName, Label, MenuItem, Popover,
    Scrollbar, Slider, Switch, TextField, TextFieldEvent, ThemeContext, Tone, Tooltip, hsla,
    menu_surface, rems_from_px,
};

use super::GraphTab;
use crate::options::{DEPTH, DISTANCE, Group, LocalLinks, Options, PART, REPEL, SIZE, TEXT_FADE};

const WIDTH: f32 = 280.;
/// So that the arrow of a section is above its first option.
const HEADER_PADDING: Pixels = px(12.);
const WHY_CLOSED: Text = tr!(
    "Parts of this vault are closed to you. A link to a file that is not here could show the \
     name of one of them, so those links stay hidden."
);
const WHY_UNKNOWN: Text = tr!(
    "Sync did not tell yet if parts of this vault are closed to you. Links to files that are not \
     here stay hidden until then."
);
/// What new groups get, in turn.
const COLORS: [Color; 8] = [
    Color::rgb(0xe5484d),
    Color::rgb(0x3e8ed0),
    Color::rgb(0xe2a336),
    Color::rgb(0x46a758),
    Color::rgb(0x8e6bd1),
    Color::rgb(0xe5734a),
    Color::rgb(0x2ba6a0),
    Color::rgb(0xd6589f),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Filters,
    Groups,
    Display,
    Forces,
}

impl Section {
    const ALL: [Self; 4] = [Self::Filters, Self::Groups, Self::Display, Self::Forces];

    fn label(self) -> Text {
        match self {
            Self::Filters => tr!("Filters"),
            Self::Groups => tr!("Groups"),
            Self::Display => tr!("Display"),
            Self::Forces => tr!("Forces"),
        }
    }
}

/// The options over the graph.
pub(super) struct Panel {
    is_open: bool,
    sections: Vec<Section>,
    search: Entity<TextField>,
    /// One for each group, in the same order.
    groups: Vec<GroupField>,
    scroll: ScrollHandle,
}

struct GroupField {
    field: Entity<TextField>,
    _changes: Subscription,
}

/// A group on its way to another place in the list.
#[derive(Clone)]
struct DraggedGroup {
    index: usize,
    group: Group,
}

impl Panel {
    pub fn new(options: &Options, window: &mut Window, cx: &mut Context<GraphTab>) -> Self {
        let search = cx.new(|cx| {
            let mut field = TextField::search(tr!("Search files"), window, cx)
                .placeholder(tr!("Search files…"));
            field.set_text(&options.search, cx);
            field
        });
        Self {
            is_open: false,
            sections: vec![Section::Filters],
            search,
            groups: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn search(&self) -> &Entity<TextField> {
        &self.search
    }
}

impl GroupField {
    fn new(index: usize, window: &mut Window, cx: &mut Context<GraphTab>) -> Self {
        let field = cx.new(|cx| {
            TextField::new(tr!("Files of this group"), window, cx)
                .placeholder(tr!("Enter a search…"))
                .size(ControlSize::Small)
        });
        let changes = cx.subscribe(&field, move |this, field, event, cx| {
            if matches!(event, TextFieldEvent::Changed) {
                let search = field.read(cx).text(cx);
                this.change(cx, |options| {
                    if let Some(group) = options.groups.get_mut(index) {
                        group.search = search;
                    }
                });
            }
        });
        Self {
            field,
            _changes: changes,
        }
    }
}

impl Render for DraggedGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .p(rems_from_px(6.))
            .rounded(cx.theme().metrics.row_radius)
            .bg(cx.theme().colors.fill_selected)
            .child(swatch(self.group.color))
            .child(Label::new(self.group.search.clone()))
    }
}

impl GraphTab {
    /// Has the fields show the options, which also change from elsewhere.
    pub(super) fn follow_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = &self.options;
        let search = self.panel.search.clone();
        if search.read(cx).text(cx) != options.search {
            search.update(cx, |field, cx| field.set_text(&options.search, cx));
        }
        let count = options.groups.len();
        self.panel.groups.truncate(count);
        for index in self.panel.groups.len()..count {
            self.panel.groups.push(GroupField::new(index, window, cx));
        }
        for (field, group) in self.panel.groups.iter().zip(&self.options.groups) {
            if field.field.read(cx).text(cx) != group.search {
                let field = field.field.clone();
                field.update(cx, |field, cx| field.set_text(&group.search, cx));
            }
        }
    }

    /// The button over the graph, and the options that it shows.
    pub(super) fn render_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = Button::icon_only("graph-options", IconName::Sliders, tr!("Graph Options"))
            .discloses(self.panel.is_open)
            .on_click(cx.listener(|this, _, window, cx| {
                this.panel.is_open = !this.panel.is_open;
                if !this.panel.is_open {
                    this.focus.focus(window, cx);
                }
                cx.notify();
            }));
        let options = self.panel.is_open.then(|| self.options_list(cx));
        div()
            .absolute()
            .top(rems_from_px(10.))
            .bottom(rems_from_px(10.))
            .right(rems_from_px(10.))
            .flex()
            .flex_col()
            .items_end()
            .gap(rems_from_px(6.))
            .child(div().occlude().child(button))
            .children(options)
    }

    fn options_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let sections = Section::ALL.map(|section| self.section(section, cx));
        let restore = Button::new("graph-restore", tr!("Restore Defaults"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .tooltip(Tooltip::new(tr!("Groups stay as they are")))
            .disabled(
                self.options == self.options.restored()
                    && self
                        .local_links()
                        .is_none_or(|links| *links == LocalLinks::default()),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let restored = this.options.restored();
                this.set_options(restored, cx);
                this.set_local_links(LocalLinks::default(), cx);
            }));
        let list = div()
            .id("graph-options-scroll")
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.panel.scroll)
            .p(rems_from_px(12.))
            .flex()
            .flex_col()
            .gap(rems_from_px(10.))
            .children(sections)
            .child(div().flex().child(restore));
        menu_surface(div().id("graph-options-list"), cx)
            .occlude()
            .relative()
            .w(rems_from_px(WIDTH))
            .min_h_0()
            .flex()
            .flex_col()
            .child(list)
            .child(Scrollbar::new(
                "graph-options-scrollbar",
                self.panel.scroll.clone(),
            ))
            .into_any_element()
    }

    fn section(&self, section: Section, cx: &mut Context<Self>) -> AnyElement {
        let is_open = self.panel.sections.contains(&section);
        let icon = match is_open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let header = Button::new(
            section.label().in_language(Language::English),
            section.label(),
        )
        .icon(icon)
        .variant(ButtonVariant::Ghost)
        .size(ControlSize::Small)
        .discloses(is_open)
        .on_click(cx.listener(move |this, _, _, cx| {
            match is_open {
                true => this.panel.sections.retain(|open| *open != section),
                false => this.panel.sections.push(section),
            }
            cx.notify();
        }));
        let content = is_open.then(|| match section {
            Section::Filters => self.filters(cx),
            Section::Groups => self.groups_list(cx),
            Section::Display => self.display(cx),
            Section::Forces => self.forces(cx),
        });
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(div().flex().ml(-HEADER_PADDING).child(header))
            .children(content.map(|content| {
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(10.))
                    .children(content)
            }))
            .into_any_element()
    }

    fn filters(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let options = &self.options;
        let why = match self.sees_everything {
            Some(true) => None,
            Some(false) => Some(WHY_CLOSED),
            None => Some(WHY_UNKNOWN),
        };
        let is_fixed = why.is_some();
        let existing_only = self.switch(
            tr!("Existing files only"),
            options.existing_only || is_fixed,
            is_fixed,
            |options, is_on| options.existing_only = is_on,
            cx,
        );
        let muted = cx.theme().colors.text_muted;
        let mut list = vec![self.panel.search.clone().into_any_element()];
        list.extend(problem(&options.search, cx));
        if let Some(links) = self.local_links() {
            list.extend(self.local_filters(links, cx));
        }
        list.extend([
            self.switch(
                tr!("Tags"),
                options.tags,
                false,
                |options, is_on| options.tags = is_on,
                cx,
            ),
            self.switch(
                tr!("Attachments"),
                options.attachments,
                false,
                |options, is_on| options.attachments = is_on,
                cx,
            ),
            existing_only,
        ]);
        list.extend(why.map(|why| note(why.into(), muted, cx)));
        // Everything near a note has a link.
        if self.local.is_none() {
            list.push(self.switch(
                tr!("Orphans"),
                options.orphans,
                false,
                |options, is_on| options.orphans = is_on,
                cx,
            ));
        }
        list
    }

    fn on_links<T: Copy + 'static>(
        assign: fn(&mut LocalLinks, T),
        cx: &Context<Self>,
    ) -> impl Fn(T, &mut Window, &mut App) + use<T> {
        let tab = cx.weak_entity();
        move |value, _, cx| {
            let change = |this: &mut Self, cx: &mut Context<Self>| {
                if let Some(mut links) = this.local_links().cloned() {
                    assign(&mut links, value);
                    this.set_local_links(links, cx);
                }
            };
            tab.update(cx, change).ok();
        }
    }

    fn local_filters(&self, links: &LocalLinks, cx: &mut Context<Self>) -> [AnyElement; 4] {
        let range = f64::from(*DEPTH.start())..=f64::from(*DEPTH.end());
        let on_change = Self::on_links(|links, depth: f64| links.depth = depth as u8, cx);
        let depth = Slider::new("depth", tr!("Depth"), links.depth.into(), range)
            .step(1.)
            .on_change(on_change);
        let depth = div().w(rems_from_px(110.)).child(depth);
        let switch = |label: Text, is_on, assign| {
            let on_toggle = Self::on_links(assign, cx);
            let control = Switch::new(label.in_language(Language::English), label, is_on)
                .size(ControlSize::Small)
                .hide_label()
                .on_toggle(on_toggle);
            row(Label::new(label), control)
        };
        [
            row(
                Label::new(tr!("Depth: {depth}", depth = links.depth)),
                depth,
            ),
            switch(tr!("Incoming links"), links.incoming, |links, is_on| {
                links.incoming = is_on;
            }),
            switch(tr!("Outgoing links"), links.outgoing, |links, is_on| {
                links.outgoing = is_on;
            }),
            switch(tr!("Neighbor links"), links.neighbors, |links, is_on| {
                links.neighbors = is_on;
            }),
        ]
    }

    fn groups_list(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let fields = self.panel.groups.iter().enumerate();
        let rows = fields.zip(self.options.groups.iter());
        let mut list: Vec<_> = rows
            .map(|((index, field), group)| self.group_row(index, field, group, cx))
            .collect();
        let add = Button::new("graph-new-group", tr!("New Group"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| {
                this.change(cx, |options| {
                    let color = COLORS[options.groups.len() % COLORS.len()];
                    let search = String::new();
                    options.groups.push(Group { search, color });
                });
            }));
        list.push(div().flex().child(add).into_any_element());
        list
    }

    fn group_row(
        &self,
        index: usize,
        field: &GroupField,
        group: &Group,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = cx.weak_entity();
        let color = ColorWell::new(
            ("graph-group-color", index),
            tr!("Color of this group"),
            Some(group.color),
        )
        .size(ControlSize::Small)
        .on_change(move |color, cx| {
            let change = |this: &mut Self, cx: &mut Context<Self>| {
                this.change(cx, |options| {
                    if let Some(group) = options.groups.get_mut(index) {
                        group.color = color;
                    }
                });
            };
            tab.update(cx, change).ok();
        });
        let last = self.options.groups.len().saturating_sub(1);
        let tab = cx.weak_entity();
        let change = move |change: fn(&mut Vec<Group>, usize)| {
            let tab = tab.clone();
            move |_: &mut Window, cx: &mut App| {
                let change = |this: &mut Self, cx: &mut Context<Self>| {
                    this.change(cx, |options| {
                        if index < options.groups.len() {
                            change(&mut options.groups, index);
                        }
                    });
                };
                tab.update(cx, change).ok();
            }
        };
        let more = Button::icon_only(
            ("graph-group-more", index),
            IconName::MoreHorizontal,
            tr!("Group Actions"),
        );
        let more = Popover::menu(more.size(ControlSize::Small), move |menu, _, _| {
            let up = change(|groups, index| move_group(groups, index, index.saturating_sub(1)));
            let down = change(|groups, index| move_group(groups, index, index + 1));
            let remove = change(|groups, index| _ = groups.remove(index));
            menu.item(MenuItem::new(tr!("Move Up"), up).disabled(index == 0))
                .item(MenuItem::new(tr!("Move Down"), down).disabled(index >= last))
                .separator()
                .item(MenuItem::new(tr!("Remove Group"), remove).destructive())
        })
        .without_arrow();
        let dragged = DraggedGroup {
            index,
            group: group.clone(),
        };
        let accent = cx.theme().colors.accent;
        let handle = div()
            .id(("graph-group-handle", index))
            .cursor_grab()
            .child(Icon::new(IconName::GripVertical))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()));
        div()
            .id(("graph-group", index))
            .flex()
            .flex_col()
            .gap(rems_from_px(4.))
            .drag_over::<DraggedGroup>(move |style, dragged, _, _| {
                // It takes the place of this one, which makes room on the side that it came from.
                let style = style.border_color(accent);
                match dragged.index < index {
                    true => style.border_b_2(),
                    false => style.border_t_2(),
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedGroup, _, cx| {
                this.change(cx, |options| {
                    move_group(&mut options.groups, dragged.index, index);
                });
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(4.))
                    .child(handle)
                    .child(div().flex_1().min_w_0().child(field.field.clone()))
                    .child(color)
                    .child(more),
            )
            .children(problem(&group.search, cx))
            .into_any_element()
    }

    fn display(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let animate = Button::new("graph-animate", tr!("Animate"))
            .icon(IconName::Play)
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .tooltip(Tooltip::new(tr!("Show how the graph grew")))
            .on_click(cx.listener(|this, _, _, cx| this.animate(cx)));
        let options = &self.options;
        vec![
            self.switch(
                tr!("Arrows"),
                options.arrows,
                false,
                |options, is_on| options.arrows = is_on,
                cx,
            ),
            self.slider(
                tr!("Text fade threshold"),
                options.text_fade,
                TEXT_FADE,
                |options, value| options.text_fade = value,
                cx,
            ),
            self.slider(
                tr!("Node size"),
                options.node_size,
                SIZE,
                |options, value| options.node_size = value,
                cx,
            ),
            self.slider(
                tr!("Link thickness"),
                options.link_thickness,
                SIZE,
                |options, value| options.link_thickness = value,
                cx,
            ),
            div().flex().child(animate).into_any_element(),
        ]
    }

    fn forces(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let options = &self.options;
        vec![
            self.slider(
                tr!("Center force"),
                options.center_force,
                PART,
                |options, value| options.center_force = value,
                cx,
            ),
            self.slider(
                tr!("Repel force"),
                options.repel_force,
                REPEL,
                |options, value| options.repel_force = value,
                cx,
            ),
            self.slider(
                tr!("Link force"),
                options.link_force,
                PART,
                |options, value| options.link_force = value,
                cx,
            ),
            self.slider(
                tr!("Link distance"),
                options.link_distance,
                DISTANCE,
                |options, value| options.link_distance = value,
                cx,
            ),
        ]
    }

    fn switch(
        &self,
        label: Text,
        is_on: bool,
        is_disabled: bool,
        assign: fn(&mut Options, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on_toggle = cx.listener(move |this, is_on: &bool, _, cx| {
            this.change(cx, |options| assign(options, *is_on));
        });
        let control = Switch::new(label.in_language(Language::English), label, is_on)
            .size(ControlSize::Small)
            .disabled(is_disabled)
            .hide_label()
            .on_toggle(move |is_on, window, cx| on_toggle(&is_on, window, cx));
        let name = Label::new(label).when(is_disabled, |name| name.tone(Tone::Muted));
        row(name, control)
    }

    fn slider(
        &self,
        label: Text,
        value: f64,
        range: RangeInclusive<f64>,
        assign: fn(&mut Options, f64),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on_change = cx.listener(move |this, value: &f64, _, cx| {
            let rounded = (value * 100.).round() / 100.;
            this.change(cx, |options| assign(options, rounded));
        });
        let slider = Slider::new(label.in_language(Language::English), label, value, range)
            .on_change(move |value, window, cx| on_change(&value, window, cx));
        row(Label::new(label), div().w(rems_from_px(110.)).child(slider))
    }
}

fn move_group(groups: &mut Vec<Group>, from: usize, to: usize) {
    if from < groups.len() && to < groups.len() {
        let group = groups.remove(from);
        groups.insert(to, group);
    }
}

fn row(name: Label, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(name)
        .child(control)
        .into_any_element()
}

fn swatch(color: Color) -> impl IntoElement {
    div()
        .size(rems_from_px(12.))
        .rounded(rems_from_px(4.))
        .bg(hsla(color))
}

/// Why a search cannot be used.
fn problem(search: &str, cx: &App) -> Option<AnyElement> {
    let error = Filter::parse(search).err()?;
    let color = cx.theme().colors.error_text;
    Some(note(error.to_string().into(), color, cx))
}

/// Small text on as many lines as it needs.
fn note(text: SharedString, color: gpui::Hsla, cx: &App) -> AnyElement {
    div()
        .text_size(cx.theme().metrics.font_size - px(1.))
        .text_color(color)
        .child(text)
        .into_any_element()
}
