use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Div, ElementId, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, RenderOnce, Role,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, prelude::FluentBuilder, px,
};
use language::tr;
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::drag_preview::DragPreview;
use crate::{
    ActiveTheme, ContextMenu, ControlStyle, Icon, IconName, IconSize, Label, Menu, SelectFirst,
    SelectLast, SelectNext, SelectPrevious, ThemeContext, actions, rems_from_px,
};

pub(crate) struct Styles {
    bar: ControlStyle,
    rest: ControlStyle,
    active: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let style = StyleRefinement::default;
        let rest = ControlStyle::new(
            style()
                .rounded_full()
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(colors.text_muted),
        )
        .hover(style().bg(colors.fill_quiet).text_color(colors.text))
        .hook(Hook::TabTrigger, theme)
        .focus_ring(theme);
        Self {
            bar: ControlStyle::new(style()).hook(Hook::TabBar, theme),
            active: ControlStyle::new(
                style()
                    .rounded_full()
                    .bg(colors.tab_active)
                    .border_1()
                    .border_color(colors.border_strong.opacity(0.5))
                    .text_color(colors.text)
                    .font_weight(FontWeight::MEDIUM),
            )
            .selected_hook(Hook::ActiveTabTrigger, &rest, theme)
            .focus_ring(theme),
            rest,
        }
    }
}

/// One tab of a [`TabBar`].
pub struct Tab {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    is_modified: bool,
    is_pinned: bool,
    make_draggable: Option<MakeDraggable>,
}

/// Lets the user drag the element of a tab, with a payload whose type only the closure knows.
type MakeDraggable = Box<dyn FnOnce(Stateful<Div>, DragPreview) -> Stateful<Div>>;

impl Tab {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            is_modified: false,
            is_pinned: false,
            make_draggable: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Marks a tab whose content is not saved yet.
    pub fn modified(mut self, is_modified: bool) -> Self {
        self.is_modified = is_modified;
        self
    }

    /// Shows a pin in the place of the close button.
    pub fn pinned(mut self, is_pinned: bool) -> Self {
        self.is_pinned = is_pinned;
        self
    }

    /// Lets the user drag the tab to where something takes a `T`, such as
    /// [`TabBar::on_drop`] of this bar or another.
    pub fn drag<T: 'static>(mut self, payload: T) -> Self {
        self.make_draggable = Some(Box::new(move |tab, preview| {
            tab.on_drag(payload, move |_, _, _, cx| cx.new(|_| preview.clone()))
        }));
        self
    }
}

type TabHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type BuildTabMenu = Rc<dyn Fn(usize, Menu, &mut Window, &mut App) -> Menu>;

/// Lets the element of a bar take one type of payload.
type AcceptDrops = Box<dyn FnOnce(Stateful<Div>, &Entity<TabBarState>) -> Stateful<Div>>;

struct TabBarState {
    focus: FocusHandle,
    scroll: ScrollHandle,
    shown: Option<usize>,
    count: usize,
    /// Where a dragged payload would go, among the tabs.
    gap: Option<usize>,
}

impl TabBarState {
    /// How many tabs have their middle before `position`.
    fn gap_at(&self, position: Point<Pixels>) -> usize {
        let x = position.x - self.scroll.offset().x;
        (0..self.count)
            .filter_map(|index| self.scroll.bounds_for_item(index))
            .take_while(|tab| tab.center().x < x)
            .count()
    }

    /// The left edge of the mark that shows the gap, from that of the bar.
    fn mark_left(&self) -> Option<Pixels> {
        let gap = self.gap?;
        let x = match self.scroll.bounds_for_item(gap) {
            Some(next) if gap < self.count => next.left() - GAP,
            _ => self
                .scroll
                .bounds_for_item(self.count.checked_sub(1)?)?
                .right(),
        };
        Some(x - self.scroll.bounds().left())
    }
}

/// The space between two tabs, and the width of the mark that shows where a drop goes.
const GAP: Pixels = px(2.0);

/// A row of tabs. It is one stop for `tab`, and the arrow keys switch between its tabs.
#[derive(IntoElement)]
pub struct TabBar {
    id: ElementId,
    label: SharedString,
    tabs: Vec<Tab>,
    active: Option<usize>,
    end: Option<AnyElement>,
    on_select: Option<TabHandler>,
    on_close: Option<TabHandler>,
    accept_drops: Vec<AcceptDrops>,
    build_menu: Option<BuildTabMenu>,
}

impl TabBar {
    /// `label` names the bar to assistive technology.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tabs: Vec::new(),
            active: None,
            end: None,
            on_select: None,
            on_close: None,
            accept_drops: Vec::new(),
            build_menu: None,
        }
    }

    pub fn tabs(mut self, tabs: impl IntoIterator<Item = Tab>) -> Self {
        self.tabs.extend(tabs);
        self
    }

    pub fn active(mut self, index: usize) -> Self {
        self.active = Some(index);
        self
    }

    /// Shows something after the tabs, such as a button that opens a new one.
    pub fn end(mut self, end: impl IntoElement) -> Self {
        self.end = Some(end.into_any_element());
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Adds a close button to every tab. A middle click closes a tab too.
    pub fn on_close(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Takes payloads of one type, from [`Tab::drag`] or any other element. Call it again for
    /// another type.
    ///
    /// The handler gets the place among the tabs as they are now, from 0 for before the first to
    /// their count for after the last. When a tab moves within its bar, removing it first shifts
    /// the places behind it by one.
    pub fn on_drop<T: 'static>(
        mut self,
        handler: impl Fn(&T, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.accept_drops.push(Box::new(move |bar, state| {
            let (hovered, dropped) = (state.clone(), state.clone());
            bar.on_drag_move::<T>(move |event, _, cx| {
                let position = event.event.position;
                let is_over = event.bounds.contains(&position);
                hovered.update(cx, |state, _| {
                    state.gap = is_over.then(|| state.gap_at(position));
                });
            })
            .on_drop::<T>(move |payload, window, cx| {
                let gap = dropped.update(cx, |state, _| {
                    state.gap = None;
                    state.gap_at(window.mouse_position())
                });
                handler(payload, gap, window, cx);
            })
        }));
        self
    }

    /// Adds a context menu to every tab. The handler gets the tab's index.
    pub fn tab_menu(
        mut self,
        build: impl Fn(usize, Menu, &mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        self.build_menu = Some(Rc::new(build));
        self
    }
}

impl RenderOnce for TabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::from((self.id.clone(), "state"));
        let state = window.use_keyed_state(key, cx, |_, cx| TabBarState {
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            shown: None,
            count: 0,
            gap: None,
        });
        let count = self.tabs.len();
        let is_dragging = cx.has_active_drag();
        state.update(cx, |state, _| {
            state.count = count;
            if !is_dragging {
                state.gap = None;
            }
            if state.shown != self.active {
                state.shown = self.active;
                if let Some(active) = self.active {
                    state.scroll.scroll_to_item(active);
                }
            }
        });
        let mark_left = state.read(cx).mark_left();
        let TabBarState { focus, scroll, .. } = state.read(cx);
        let (focus, scroll) = (focus.clone(), scroll.clone());
        let is_focus_visible = focus.is_focused(window) && window.last_input_was_keyboard();

        let styles = cx.styles();
        let theme = cx.theme();
        let active = self.active.filter(|active| *active < count);
        let tabs: Vec<_> = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(index, tab)| {
                let is_active = active == Some(index);
                let style = if is_active {
                    &styles.tab.active
                } else {
                    &styles.tab.rest
                };
                let on_select = self.on_select.clone();
                let on_close = self.on_close.clone().filter(|_| !tab.is_pinned);
                let on_middle_click = on_close.clone();
                let close = on_close.map(|on_close| {
                    div()
                        .id("close")
                        .role(Role::Button)
                        .aria_label(tr!("Close {label}", label = tab.label))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(rems_from_px(20.0))
                        .rounded(rems_from_px(5.0))
                        .text_color(theme.colors.text_muted)
                        .hover(|style| {
                            style
                                .bg(theme.colors.fill_quiet_strong)
                                .text_color(theme.colors.text)
                        })
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_close(index, window, cx);
                        })
                        .when(!is_active, |close| {
                            close
                                .opacity(0.0)
                                .group_hover("tab", |close| close.opacity(1.0))
                        })
                        .child(Icon::new(IconName::Close).size(IconSize::Small))
                });
                let menu_id = ElementId::from((tab.id.clone(), "menu"));
                let preview = DragPreview {
                    label: tab.label.clone(),
                    icon: tab.icon.map(Icon::new),
                };
                let element = style
                    .apply(div().id(tab.id), window)
                    .group("tab")
                    .role(Role::Tab)
                    .aria_label(match (tab.is_pinned, tab.is_modified) {
                        (false, false) => tab.label.clone(),
                        (true, false) => tr!("{label}, pinned", label = tab.label).into(),
                        (false, true) => tr!("{label}, not saved", label = tab.label).into(),
                        (true, true) => tr!("{label}, pinned, not saved", label = tab.label).into(),
                    })
                    .aria_selected(is_active)
                    .aria_position_in_set(index + 1)
                    .aria_size_of_set(count)
                    .when(is_active, |element| element.track_focus(&focus))
                    .when_some(tab.make_draggable, |element, make_draggable| {
                        make_draggable(element, preview)
                    })
                    .map(|element| {
                        if is_active && is_focus_visible {
                            style.apply_focus_ring(element)
                        } else {
                            element
                        }
                    })
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(rems_from_px(6.0))
                    .h(theme.metrics.control_height)
                    .min_w(rems_from_px(80.0))
                    .max_w(rems_from_px(220.0))
                    .pl(rems_from_px(10.0))
                    .pr(rems_from_px(if close.is_some() { 5.0 } else { 10.0 }))
                    .when_some(on_select, |element, on_select| {
                        element.on_click(move |_, window, cx| on_select(index, window, cx))
                    })
                    .when_some(on_middle_click, |element, on_close| {
                        element.on_mouse_up(MouseButton::Middle, move |_, window, cx| {
                            on_close(index, window, cx);
                        })
                    })
                    .children(tab.icon.map(|icon| Icon::new(icon).size(IconSize::Small)))
                    .child(div().flex_1().min_w_0().child(Label::new(tab.label)))
                    .when(tab.is_modified, |element| {
                        element.child(
                            div()
                                .flex_none()
                                .size(rems_from_px(6.0))
                                .rounded_full()
                                .bg(theme.colors.tab_accent),
                        )
                    })
                    .when(tab.is_pinned, |element| {
                        let pin = Icon::new(IconName::Pin).size(IconSize::Small);
                        element.child(div().flex_none().child(pin))
                    })
                    .children(close);
                match self.build_menu.clone() {
                    Some(build) => ContextMenu::new(menu_id, move |menu, window, cx| {
                        build(index, menu, window, cx)
                    })
                    .flex_none()
                    .child(element)
                    .into_any_element(),
                    None => element.into_any_element(),
                }
            })
            .collect();

        let select = |target: fn(usize, usize) -> usize| {
            let on_select = self.on_select.clone();
            move |window: &mut Window, cx: &mut App| {
                if let (Some(on_select), Some(active), true) = (&on_select, active, count > 0) {
                    on_select(target(active, count), window, cx);
                }
            }
        };
        let next = select(|active, count| (active + 1) % count);
        let previous = select(|active, count| (active + count - 1) % count);
        let first = select(|_, _| 0);
        let last = select(|_, count| count - 1);

        let bar = div()
            .id(self.id)
            .key_context(actions::TAB_BAR)
            .when(active.is_none(), |bar| bar.track_focus(&focus))
            .role(Role::TabList)
            .aria_label(self.label)
            .on_action(move |_: &SelectNext, window, cx| next(window, cx))
            .on_action(move |_: &SelectPrevious, window, cx| previous(window, cx))
            .on_action(move |_: &SelectFirst, window, cx| first(window, cx))
            .on_action(move |_: &SelectLast, window, cx| last(window, cx))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(GAP)
            .p(rems_from_px(4.0))
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .children(tabs)
            .children(mark_left.map(|left| {
                div()
                    .absolute()
                    .top(rems_from_px(4.0))
                    .bottom(rems_from_px(4.0))
                    .left(left)
                    .w(GAP)
                    .rounded_full()
                    .bg(theme.colors.accent)
            }));
        let bar = self
            .accept_drops
            .into_iter()
            .fold(bar, |bar, accept| accept(bar, &state));
        styles
            .tab
            .bar
            .apply_rest(div())
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .child(bar)
            .children(self.end)
    }
}
