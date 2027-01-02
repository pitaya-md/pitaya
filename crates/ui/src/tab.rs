use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Point, RenderOnce, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, TextRun, Window,
    canvas, div, font, prelude::FluentBuilder, px,
};
use language::tr;
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::tab_motion::{RaisedTabs, Shifted, TabCard, TabMotion};
use crate::{
    ActiveTheme, ContextMenu, ControlStyle, Icon, IconName, IconSize, Label, Menu, SelectFirst,
    SelectLast, SelectNext, SelectPrevious, ThemeContext, actions, readable_on, rems_from_px,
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
                .rounded(rems_from_px(8.0))
                .text_color(colors.text_muted),
        )
        .hover(style().bg(colors.fill_quiet).text_color(colors.text))
        .hook(Hook::TabTrigger, theme)
        .focus_ring(theme);
        let themed =
            ControlStyle::new(style().text_color(colors.text)).hook(Hook::ActiveTabTrigger, theme);
        let text = themed.rest().text.color.unwrap_or(colors.text);
        let active = ControlStyle::new(
            style()
                .rounded(rems_from_px(8.0))
                .text_color(readable_on(text, colors.background))
                .font_weight(themed.rest().text.font_weight.unwrap_or(FontWeight::MEDIUM)),
        )
        .focus_ring(theme);
        Self {
            bar: ControlStyle::new(style()).hook(Hook::TabBar, theme),
            active,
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
type MakeDraggable = Box<dyn FnOnce(Stateful<Div>, Hold) -> Stateful<Div>>;
/// Makes the card of a tab, and tells its bar that the pointer has it at this place.
type Hold = Box<dyn Fn(Point<Pixels>, &mut App) -> Entity<TabCard>>;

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
        self.make_draggable = Some(Box::new(move |tab, hold| {
            tab.on_drag(payload, move |_, grip, _, cx| hold(grip, cx))
        }));
        self
    }
}

type TabHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type BuildTabMenu = Rc<dyn Fn(usize, Menu, &mut Window, &mut App) -> Menu>;

/// Lets the element of a bar take one type of payload.
type AcceptDrops = Box<dyn FnOnce(Stateful<Div>, &Entity<TabBarState>) -> Stateful<Div>>;

pub(crate) struct TabBarState {
    focus: FocusHandle,
    scroll: ScrollHandle,
    shown: Option<usize>,
    pub(crate) motion: TabMotion,
}

impl TabBarState {
    /// Where the first tab starts in the window, also when it is scrolled out of sight.
    pub(crate) fn first(&self) -> Pixels {
        self.scroll.bounds().left() + self.scroll.offset().x
    }
}

/// The space above the active tab.
const ABOVE: Pixels = px(4.0);
/// The least width of a tab with a long title, in a bar that has no room for all of them.
const LEAST_WIDTH: Pixels = px(124.0);
const MOST_WIDTH: Pixels = px(220.0);
/// The space between the edge of a tab and what lights up under the pointer.
const INSET: Pixels = px(3.0);
const TEXT_LEFT: Pixels = px(11.0);
const TEXT_RIGHT: Pixels = px(5.0);
const INNER_GAP: Pixels = px(4.0);
/// The room for the close button, the pin or the mark of what is not saved.
const SIGN: Pixels = px(20.0);

/// A row of tabs. It is one stop for `tab`, and the arrow keys switch between its tabs.
#[derive(IntoElement)]
pub struct TabBar {
    id: ElementId,
    label: SharedString,
    tabs: Vec<Tab>,
    active: Option<usize>,
    end: Option<AnyElement>,
    raised: Option<RaisedTabs>,
    is_current: bool,
    on_select: Option<TabHandler>,
    on_close: Option<TabHandler>,
    accept_drops: Vec<AcceptDrops>,
    build_menu: Option<BuildTabMenu>,
}

impl TabBar {
    /// A bar with a smaller font has the same height, as the row at the top of a window does.
    pub const HEIGHT: Pixels = px(38.0);
    pub const ABOVE_ACTIVE: Pixels = ABOVE;

    /// `label` names the bar to assistive technology.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tabs: Vec::new(),
            active: None,
            end: None,
            raised: None,
            is_current: true,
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

    /// Shows something after the tabs, such as a button that opens a new one. What is dropped on it
    /// goes after the last tab.
    pub fn end(mut self, end: impl IntoElement) -> Self {
        self.end = Some(end.into_any_element());
        self
    }

    /// Leaves the shape of the active tab to what is behind the bar, which finds it in `raised`.
    pub fn raised(mut self, raised: RaisedTabs) -> Self {
        self.raised = Some(raised);
        self
    }

    /// Whether the keyboard is in what the bar shows, and not beside another bar.
    pub fn current(mut self, is_current: bool) -> Self {
        self.is_current = is_current;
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
                let pointer = event.event.position;
                let pointer = event.bounds.contains(&pointer).then_some(pointer);
                hovered.update(cx, |state, _| {
                    let first = state.first();
                    state.motion.make_room(pointer, first);
                });
            })
            .on_drop::<T>(move |payload, window, cx| {
                let state = dropped.read(cx);
                let gap = state.motion.drop_at(window.mouse_position(), state.first());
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
        let row_id = ElementId::from((self.id.clone(), "row"));
        let state = window.use_keyed_state(key, cx, |_, cx| TabBarState {
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            shown: None,
            motion: TabMotion::default(),
        });
        let count = self.tabs.len();
        let ids: Vec<_> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
        let pointer = window.mouse_position();
        let is_moving = state.update(cx, |state, cx| {
            let is_moving = state.motion.advance(&ids, self.active, pointer, cx);
            let is_growing = self.active.is_some_and(|tab| state.motion.is_growing(tab));
            if state.shown != self.active || is_growing && !cx.has_active_drag() {
                state.shown = self.active;
                if let Some(active) = self.active {
                    state.scroll.scroll_to_item(active);
                }
            }
            is_moving
        });
        if is_moving {
            window.request_animation_frame();
        }
        let TabBarState { focus, scroll, .. } = state.read(cx);
        let (focus, scroll) = (focus.clone(), scroll.clone());
        let is_focus_visible = focus.is_focused(window) && window.last_input_was_keyboard();

        let styles = cx.styles();
        let theme = cx.theme();
        let active = self.active.filter(|active| *active < count);
        let end_room = state.read(cx).motion.end_room();
        let full = theme.metrics.scaled(MOST_WIDTH);
        let wholes: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                let has_sign = self.on_close.is_some() || tab.is_pinned || tab.is_modified;
                whole_width(&tab.label, has_sign, window, cx)
            })
            .collect();
        let together = wholes
            .iter()
            .fold(Pixels::ZERO, |sum, whole| sum + (*whole).min(full));
        let has_room = state.read(cx).motion.has_room(together);
        let tabs: Vec<_> = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(index, tab)| {
                let is_active = active == Some(index);
                let look = state.read(cx).motion.look(index);
                let style = if is_active {
                    &styles.tab.active
                } else {
                    &styles.tab.rest
                };
                let on_select = self.on_select.clone();
                let on_close = self.on_close.clone().filter(|_| !tab.is_pinned);
                let on_middle_click = on_close.clone();
                let has_sign = on_close.is_some() || tab.is_pinned || tab.is_modified;
                let close = on_close.map(|on_close| {
                    div()
                        .id("close")
                        .role(Role::Button)
                        .aria_label(tr!("Close {label}", label = tab.label))
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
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
                        .when(!is_active || tab.is_modified, |close| {
                            close
                                .opacity(0.0)
                                .group_hover("tab", |close| close.opacity(1.0))
                        })
                        .child(Icon::new(IconName::Close).size(IconSize::Small))
                });
                let gives_way = close.is_some();
                let sign = has_sign.then(|| {
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(rems_from_px(f32::from(SIGN)))
                        .when(tab.is_pinned, |sign| {
                            sign.child(Icon::new(IconName::Pin).size(IconSize::Small))
                        })
                        .when(tab.is_modified, |sign| {
                            sign.child(
                                div()
                                    .when(tab.is_pinned, |dot| dot.absolute().top_0().right_0())
                                    .size(rems_from_px(6.0))
                                    .rounded_full()
                                    .bg(theme.colors.tab_accent)
                                    .when(gives_way, |dot| {
                                        dot.group_hover("tab", |dot| dot.opacity(0.0))
                                    }),
                            )
                        })
                        .children(close)
                });
                let whole = wholes[index];
                let least = if has_room {
                    whole.min(full)
                } else {
                    whole.min(theme.metrics.scaled(LEAST_WIDTH))
                };
                let least = least * look.grow;
                let most = if look.grow == 1.0 {
                    full
                } else {
                    whole.min(full) * look.grow
                };
                let menu_id = ElementId::from((tab.id.clone(), "menu"));
                let (held, bar) = (tab.id.clone(), state.clone());
                let (label, icon) = (tab.label.clone(), tab.icon);
                let hold: Hold = Box::new(move |grip, cx| {
                    bar.update(cx, |bar, _| bar.motion.hold(held.clone(), grip.x));
                    TabCard::new(label.clone(), icon, bar.clone(), cx)
                });
                let outline = if look.is_lifted && !is_active {
                    px(1.0)
                } else {
                    px(0.0)
                };
                let shown = style
                    .apply_rest(div())
                    .when(!is_active, |shown| {
                        shown.group_hover("tab", |_| style.hovered().clone())
                    })
                    .when(look.is_lifted, |shown| {
                        shown
                            .bg(theme.colors.background)
                            .text_color(theme.colors.text)
                            .when(!is_active, |shown| {
                                shown
                                    .border_1()
                                    .border_color(theme.colors.border)
                                    .shadow(theme.elevations.menu.clone())
                            })
                    })
                    .when(is_active && !self.is_current, |shown| {
                        shown
                            .text_color(theme.colors.text_secondary)
                            .font_weight(FontWeight::NORMAL)
                    })
                    .map(|shown| {
                        if is_active && is_focus_visible {
                            style.apply_focus_ring(shown)
                        } else {
                            shown
                        }
                    })
                    .relative()
                    .flex()
                    .map(|shown| {
                        // The title of a new tab is uncovered, rather than cut off in other places.
                        if look.grow != 1.0 && has_room {
                            shown.flex_none().w(whole.min(full) - INSET * 2.0)
                        } else {
                            shown.flex_1().min_w_0()
                        }
                    })
                    .items_center()
                    .gap(rems_from_px(f32::from(INNER_GAP)))
                    .h(rems_from_px(26.0))
                    .pl(rems_from_px(f32::from(TEXT_LEFT - outline)))
                    .pr(rems_from_px(f32::from(TEXT_RIGHT - outline)))
                    .children(tab.icon.map(|icon| Icon::new(icon).size(IconSize::Small)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Label::new(tab.label.clone())),
                    )
                    .children(sign);
                let own_shape = (is_active && self.raised.is_none()).then(|| {
                    div()
                        .absolute()
                        .top(ABOVE)
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .rounded_t(px(12.0))
                        .bg(theme.colors.background)
                });
                let is_beside_plain = !is_active && index + 1 < count && active != Some(index + 1);
                let id = tab.id.clone();
                let element = div()
                    .id(tab.id)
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
                        make_draggable(element, hold)
                    })
                    .relative()
                    .flex()
                    .flex_grow_1()
                    .min_w_0()
                    .items_center()
                    .h(Self::HEIGHT)
                    .px(INSET)
                    .when(look.grow != 1.0, |element| {
                        element.overflow_hidden().opacity(look.opacity)
                    })
                    .when_some(on_select, |element, on_select| {
                        element.on_click(move |_, window, cx| on_select(index, window, cx))
                    })
                    .when_some(on_middle_click, |element, on_close| {
                        element.on_mouse_up(MouseButton::Middle, move |_, window, cx| {
                            on_close(index, window, cx);
                        })
                    })
                    .children(own_shape)
                    .child(shown)
                    .when(is_beside_plain, |element| {
                        element.child(
                            div()
                                .absolute()
                                .top(px(12.0))
                                .bottom(px(12.0))
                                .right_0()
                                .w(px(1.0))
                                .bg(theme.colors.border)
                                .group_hover("tab", |line| line.opacity(0.0)),
                        )
                    });
                let child = match self.build_menu.clone() {
                    Some(build) => ContextMenu::new(menu_id, move |menu, window, cx| {
                        build(index, menu, window, cx)
                    })
                    .flex()
                    .min_w(least)
                    .max_w(most)
                    .child(element)
                    .into_any_element(),
                    None => element.min_w(least).max_w(most).into_any_element(),
                };
                Shifted {
                    id: Some(id),
                    state: state.clone(),
                    raised: self.raised.clone(),
                    is_lifted: look.is_lifted,
                    child: Some(div().flex().pl(look.room).child(child).into_any_element()),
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
            .flex_initial()
            .min_w_0()
            .items_center()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .children(tabs)
            .child(Shifted {
                id: None,
                state: state.clone(),
                raised: self.raised.clone(),
                is_lifted: false,
                child: Some(
                    div()
                        .flex_none()
                        .h(Self::HEIGHT)
                        .w(end_room)
                        .into_any_element(),
                ),
            });
        let mut bar_style = styles.tab.bar.rest().clone();
        if self.raised.is_some() {
            bar_style.background = None;
            bar_style.border_widths = Default::default();
        }
        let measured = state.clone();
        let measure = move |area, _: &mut Window, cx: &mut App| {
            measured.update(cx, |state, _| state.motion.set_area(area));
        };
        let row = ControlStyle::new(bar_style)
            .apply_rest(div())
            .id(row_id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .child(canvas(measure, |_, (), _, _| {}).absolute().inset_0())
            .child(bar)
            .children(self.end);
        self.accept_drops
            .into_iter()
            .fold(row, |row, accept| accept(row, &state))
    }
}

/// The width of a tab that shows its whole title.
fn whole_width(label: &SharedString, has_sign: bool, window: &Window, cx: &App) -> Pixels {
    let theme = cx.theme();
    let mut font = font(theme.fonts.ui.family.clone());
    font.weight = FontWeight::MEDIUM;
    let run = TextRun {
        len: label.len(),
        font,
        color: theme.colors.text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = theme.metrics.font_size;
    let text = window
        .text_system()
        .shape_line(label.clone(), size, &[run], None);
    let sign = if has_sign {
        INNER_GAP + SIGN
    } else {
        Pixels::ZERO
    };
    let around = theme.metrics.scaled(TEXT_LEFT + TEXT_RIGHT + sign) + INSET * 2.;
    text.width() + around
}
