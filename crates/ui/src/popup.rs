use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, AnyView, App, AppContext, Bounds, Context,
    DismissEvent, Div, ElementId, Entity, EntityId, EventEmitter, FocusHandle, Global,
    InteractiveElement, IntoElement, ManagedView, MouseButton, ParentElement, Pixels, Point,
    Render, RenderOnce, Stateful, StyleRefinement, Styled, Subscription, Task, TaskExt, Window,
    anchored, deferred, div, point, px,
};
use native_ui::MenuPlace;
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::menu::{MenuView, Room};
use crate::{ActiveTheme, Button, Cancel, ControlStyle, Menu, ShowContextMenu, actions};

const MENU_PADDING: Pixels = px(6.0);
/// The padding and border of [`menu_surface`] around its rows.
pub const MENU_INSET: Pixels = px(7.0);

pub(crate) struct Styles {
    popover: ControlStyle,
    compact_popover: ControlStyle,
    dropdown_menu: ControlStyle,
    context_menu: ControlStyle,
    choices: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let surface = |padding| {
            ControlStyle::new(
                StyleRefinement::default()
                    .p(padding)
                    .rounded(theme.metrics.radius + px(2.0))
                    .border_1()
                    .border_color(colors.menu_border)
                    .bg(colors.menu)
                    .text_color(colors.text)
                    .shadow(theme.elevations.menu.clone()),
            )
        };
        Self {
            popover: surface(px(12.0)).hook(Hook::Popover, theme),
            compact_popover: surface(MENU_PADDING).hook(Hook::Popover, theme),
            dropdown_menu: surface(MENU_PADDING).hook(Hook::DropdownMenu, theme),
            context_menu: surface(MENU_PADDING).hook(Hook::ContextMenu, theme),
            choices: surface(MENU_PADDING).hook(Hook::Select, theme),
        }
    }
}

/// Gives an element the look of a menu, for lists and bars over the content that do not take the
/// focus as a [`Popover`] does.
pub fn menu_surface(element: Stateful<Div>, cx: &App) -> Stateful<Div> {
    let styles = cx.styles();
    styles.popup.dropdown_menu.apply_rest(element)
}

#[derive(Clone, Copy)]
enum Surface {
    Popover,
    CompactPopover,
    DropdownMenu,
    ContextMenu,
    /// The menu of a [`PopUpButton`](crate::PopUpButton).
    Choices,
}

impl Styles {
    fn get(&self, surface: Surface) -> &ControlStyle {
        match surface {
            Surface::Popover => &self.popover,
            Surface::CompactPopover => &self.compact_popover,
            Surface::DropdownMenu => &self.dropdown_menu,
            Surface::ContextMenu => &self.context_menu,
            Surface::Choices => &self.choices,
        }
    }
}

/// The open popups of all windows, from the outermost. A press outside only dismisses the last,
/// because the others hold it.
#[derive(Default)]
struct OpenPopups(Vec<EntityId>);

impl Global for OpenPopups {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(OpenPopups::default());
}

struct OpenPopup {
    view: AnyView,
    /// Everything in the popup, where a press can move the focus from one control to another.
    area: FocusHandle,
    previous_focus: Option<FocusHandle>,
    /// Where it opened, or `None` for one that belongs to its trigger.
    position: Option<Point<Pixels>>,
    _subscriptions: [Subscription; 3],
}

/// Keeps one popup open next to the element that owns this state.
pub(crate) struct PopupState {
    open: Option<OpenPopup>,
    has_system_menu: bool,
    is_above: bool,
    owner_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl PopupState {
    fn new(cx: &mut Context<Self>) -> Self {
        let id = cx.entity_id();
        cx.on_release(move |_, cx| forget(id, cx)).detach();
        Self {
            open: None,
            has_system_menu: false,
            is_above: false,
            owner_bounds: Rc::default(),
        }
    }

    fn open<V: ManagedView>(
        &mut self,
        view: Entity<V>,
        position: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close(window, cx);
        let focus = view.read(cx).focus_handle(cx);
        let area = cx.focus_handle().tab_stop(false);
        let subscriptions = [
            cx.subscribe_in(&view, window, |this, _, _: &DismissEvent, window, cx| {
                this.close(window, cx);
            }),
            cx.on_focus_out(&area, window, |this, _, window, cx| {
                this.close(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.close(window, cx);
                }
            }),
        ];
        let previous_focus = window.focused(cx);
        window.focus(&focus, cx);
        self.open = Some(OpenPopup {
            view: view.into(),
            area,
            previous_focus,
            position,
            _subscriptions: subscriptions,
        });
        let id = cx.entity_id();
        cx.global_mut::<OpenPopups>().0.push(id);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.open.take() else {
            return;
        };
        forget(cx.entity_id(), cx);
        if popup.area.contains_focused(window, cx)
            && let Some(previous) = &popup.previous_focus
        {
            window.focus(previous, cx);
        }
        cx.notify();
    }

    fn is_topmost(&self, cx: &Context<Self>) -> bool {
        cx.global::<OpenPopups>().0.last() == Some(&cx.entity_id())
    }
}

/// The room for a menu below its button, or above it when it only fits there or has more room there.
fn room_beside(button: Bounds<Pixels>, height: Pixels, window: &Window) -> (Room, bool) {
    let taken = TRIGGER_GAP + WINDOW_MARGIN + MENU_INSET * 2.0;
    let below = window.viewport_size().height - button.bottom() - taken;
    let above = button.top() - taken;
    let is_above = height > below && above > below;
    let room = Room {
        narrowest: button.size.width - MENU_INSET * 2.0,
        highest: height.min(if is_above { above } else { below }),
    };
    (room, is_above)
}

/// Opens a menu, which is the system's where it has menus for apps. The app draws the choices of a
/// [`PopUpButton`](crate::PopUpButton) on every system.
///
/// `pressed` is the button whose press opens it.
fn open_menu(
    state: &Entity<PopupState>,
    menu: Menu,
    place: Place,
    pressed: Option<MouseButton>,
    window: &mut Window,
    cx: &mut App,
) {
    let trigger = state.read(cx).owner_bounds.get();
    let system_place = match place {
        Place::At(position) => Some(MenuPlace::At(position)),
        Place::Below => Some(MenuPlace::Below(trigger)),
        Place::Choices => None,
    };
    let Some(system_place) = system_place.filter(|_| native_ui::has_menus(window)) else {
        let (view, position, is_above) = match place {
            Place::At(position) => (MenuView::new(menu, window, cx), Some(position), false),
            Place::Below => (MenuView::new(menu, window, cx), None, false),
            Place::Choices => {
                let (room, is_above) = room_beside(trigger, menu.height_of_choices(window), window);
                (MenuView::choices(menu, room, window, cx), None, is_above)
            }
        };
        let view = cx.new(|_| view);
        state.update(cx, |state, cx| {
            state.is_above = is_above;
            state.open(view, position, window, cx);
        });
        return;
    };
    let system_menu = menu.system_menu(window);
    let chosen = native_ui::show_menu(&system_menu, system_place, pressed, window, cx);
    state.update(cx, |state, cx| {
        state.has_system_menu = true;
        cx.notify();
    });
    let state = state.downgrade();
    let answer = window.spawn(cx, async move |cx| {
        let chosen = chosen.await;
        let command = chosen.and_then(|index| menu.command(index));
        cx.update(|window, cx| {
            if let Some(state) = state.upgrade() {
                state.update(cx, |state, cx| {
                    state.has_system_menu = false;
                    cx.notify();
                });
            }
            if let Some(command) = command {
                command(window, cx);
            }
        })
    });
    answer.detach_and_log_err(cx);
}

#[derive(Clone, Copy)]
pub(crate) enum Place {
    At(Point<Pixels>),
    Below,
    /// Below the button, for a menu that chooses its value.
    Choices,
}

fn forget(popup: EntityId, cx: &mut App) {
    cx.global_mut::<OpenPopups>()
        .0
        .retain(|open| *open != popup);
}

/// The space between a popup and its trigger, and between a popup and the edge of the window.
const TRIGGER_GAP: Pixels = px(4.0);
const WINDOW_MARGIN: Pixels = px(8.0);
const FADE_IN: Duration = Duration::from_millis(120);

/// The popup itself, over everything else in the window.
fn layer(
    state: &Entity<PopupState>,
    surface: Surface,
    align: Align,
    cx: &App,
) -> Option<AnyElement> {
    let PopupState {
        open,
        owner_bounds,
        is_above,
        ..
    } = state.read(cx);
    let popup = open.as_ref()?;
    let place = match popup.position {
        Some(position) => anchored().position(position),
        None => {
            let (anchor, corner) = match (align, is_above) {
                (Align::Start, false) => (Anchor::TopLeft, Anchor::BottomLeft),
                (Align::End, false) => (Anchor::TopRight, Anchor::BottomRight),
                (Align::Start, true) => (Anchor::BottomLeft, Anchor::TopLeft),
                (Align::End, true) => (Anchor::BottomRight, Anchor::TopRight),
            };
            let gap = if *is_above { -TRIGGER_GAP } else { TRIGGER_GAP };
            anchored()
                .anchor(anchor)
                .attach(owner_bounds.get(), corner)
                .offset(point(px(0.0), gap))
        }
    };
    let styles = cx.styles();
    let content = styles
        .popup
        .get(surface)
        .apply_rest(div().id("popup"))
        .key_context(actions::POPUP)
        .track_focus(&popup.area)
        .occlude()
        .on_action({
            let state = state.clone();
            move |_: &Cancel, window, cx| state.update(cx, |state, cx| state.close(window, cx))
        })
        .on_mouse_down_out({
            let state = state.clone();
            move |event, window, cx| {
                state.update(cx, |state, cx| {
                    if !state.is_topmost(cx) {
                        return;
                    }
                    // The second press of the double click that opened it.
                    if event.click_count > 1 {
                        return cx.stop_propagation();
                    }
                    state.close(window, cx);
                    // The press only dismisses, as it does for the system's own menus. A right
                    // press goes on, so that it can open the next context menu.
                    if event.button != MouseButton::Right {
                        cx.stop_propagation();
                    }
                });
            }
        })
        .child(popup.view.clone())
        .with_animation("fade-in", Animation::new(FADE_IN), |popup, progress| {
            popup.opacity(progress)
        });
    let place = place.snap_to_window_with_margin(WINDOW_MARGIN);
    Some(
        deferred(place.child(content))
            .with_priority(1)
            .into_any_element(),
    )
}

/// Which edge of its trigger a popup lines up with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    End,
}

type Open = Rc<dyn Fn(&mut PopupState, &mut Window, &mut Context<PopupState>)>;
pub(crate) type BuildMenu = Rc<dyn Fn(Menu, &mut Window, &mut App) -> Menu>;
type PrepareMenu = Rc<dyn Fn(&mut Window, &mut App) -> Option<Task<()>>>;

enum Content {
    View(Open),
    Menu(BuildMenu),
}

/// A button that opens a popup under itself.
///
/// The popup closes with `escape`, a press outside, or a [`DismissEvent`] from its view, and gives
/// the focus back to what had it. A menu is the system's where it has menus for apps.
#[derive(IntoElement)]
pub struct Popover {
    trigger: Button,
    content: Content,
    align: Align,
    fills_width: bool,
    has_arrow: bool,
    is_compact: bool,
}

impl Popover {
    pub fn new<V: ManagedView>(
        trigger: Button,
        build: impl Fn(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        Self {
            trigger,
            align: Align::default(),
            fills_width: false,
            has_arrow: true,
            is_compact: false,
            content: Content::View(Rc::new(move |state, window, cx| {
                let view = build(window, cx);
                state.open(view, None, window, cx);
            })),
        }
    }

    /// A dropdown menu.
    pub fn menu(
        trigger: Button,
        build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        Self {
            trigger,
            align: Align::default(),
            fills_width: false,
            has_arrow: true,
            is_compact: false,
            content: Content::Menu(Rc::new(build)),
        }
    }

    /// Leaves out the arrow that the button of a menu has, for one beside buttons without it.
    pub fn without_arrow(mut self) -> Self {
        self.has_arrow = false;
        self
    }

    /// Leaves as little room around the view as a menu has, for one with rows that light up.
    pub fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    /// Makes the trigger as wide as its place, which lays out its children in a row.
    pub fn fills_width(mut self) -> Self {
        self.fills_width = true;
        self
    }

    /// The system places its own menus, and always lines them up with the start.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
}

fn popup_state(owner: &ElementId, window: &mut Window, cx: &mut App) -> Entity<PopupState> {
    let key = ElementId::NamedChild(Arc::new(owner.clone()), "popup".into());
    window.use_keyed_state(key, cx, |_, cx| PopupState::new(cx))
}

/// Where the element that opens a popup was last drawn.
pub(crate) fn owner_bounds(owner: &ElementId, window: &mut Window, cx: &mut App) -> Bounds<Pixels> {
    popup_state(owner, window, cx).read(cx).owner_bounds.get()
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = match self.content {
            Content::View(open) => open,
            Content::Menu(build) => {
                let trigger = match self.has_arrow {
                    true => self.trigger.pulls_down(),
                    false => self.trigger,
                };
                return menu_button(trigger, build, Place::Below, self.align, window, cx);
            }
        };
        let state = popup_state(self.trigger.id(), window, cx);
        let surface = match self.is_compact {
            true => Surface::CompactPopover,
            false => Surface::Popover,
        };
        let layer = layer(&state, surface, self.align, cx);
        let owner_bounds = state.read(cx).owner_bounds.clone();
        let trigger = self
            .trigger
            .expanded(layer.is_some())
            .on_click(move |_, window, cx| {
                state.update(cx, |state, cx| open(state, window, cx));
            });
        let popover = with_layer(trigger, owner_bounds, layer);
        match self.fills_width {
            true => popover.flex_1().min_w_0(),
            false => popover,
        }
    }
}

/// A button that opens a menu: as the mouse goes down when the system shows the menu, and like
/// other buttons when the app does.
pub(crate) fn menu_button(
    trigger: Button,
    build: BuildMenu,
    place: Place,
    align: Align,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let state = popup_state(trigger.id(), window, cx);
    let surface = match place {
        Place::Choices => Surface::Choices,
        Place::At(_) | Place::Below => Surface::DropdownMenu,
    };
    let layer = layer(&state, surface, align, cx);
    let is_open = layer.is_some() || state.read(cx).has_system_menu;
    let owner_bounds = state.read(cx).owner_bounds.clone();
    let open = Rc::new(move |pressed, window: &mut Window, cx: &mut App| {
        let menu = build(Menu::new(window, cx), window, cx);
        open_menu(&state, menu, place, pressed, window, cx);
    });
    let trigger = trigger.expanded(is_open).on_click({
        let open = open.clone();
        move |_, window, cx| open(None, window, cx)
    });
    let is_systems = native_ui::has_menus(window) && !matches!(place, Place::Choices);
    let trigger = if is_systems {
        trigger.on_press(move |window, cx| open(Some(MouseButton::Left), window, cx))
    } else {
        trigger
    };
    with_layer(trigger, owner_bounds, layer)
}

fn with_layer(
    trigger: Button,
    owner_bounds: Rc<Cell<Bounds<Pixels>>>,
    layer: Option<AnyElement>,
) -> Div {
    div()
        .flex_none()
        .on_children_prepainted(move |children, _, _| {
            if let Some(trigger) = children.first() {
                owner_bounds.set(*trigger);
            }
        })
        .child(trigger)
        .children(layer)
}

/// A menu that opens at a point and not at an element, for the window that draws this view.
pub struct FloatingMenu {
    state: Entity<PopupState>,
    is_open: bool,
    _subscription: Subscription,
}

/// The menu is closed, with an item chosen or without.
impl EventEmitter<DismissEvent> for FloatingMenu {}

impl FloatingMenu {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let state = cx.new(PopupState::new);
        let _subscription = cx.observe(&state, |this, state, cx| {
            let state = state.read(cx);
            let is_open = state.open.is_some() || state.has_system_menu;
            if std::mem::replace(&mut this.is_open, is_open) && !is_open {
                cx.emit(DismissEvent);
            }
            cx.notify();
        });
        Self {
            state,
            is_open: false,
            _subscription,
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn show(
        &self,
        build: impl FnOnce(Menu, &mut App) -> Menu,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let menu = build(Menu::new(window, cx), cx);
        let place = Place::At(position);
        open_menu(&self.state, menu, place, None, window, cx);
    }
}

impl Render for FloatingMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = layer(&self.state, Surface::ContextMenu, Align::Start, cx);
        div().absolute().children(layer)
    }
}

/// An area with a context menu, which a right click opens at the mouse and `shift-f10` at the
/// area's corner. Areas may nest, and the innermost one wins.
#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    build: BuildMenu,
    prepare: Option<PrepareMenu>,
}

impl ContextMenu {
    pub fn new(
        id: impl Into<ElementId>,
        build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            children: Vec::new(),
            build: Rc::new(build),
            prepare: None,
        }
    }

    /// Runs before the menu is built. When it returns a task, the menu opens after it, so it must
    /// end soon.
    pub fn prepare(
        mut self,
        prepare: impl Fn(&mut Window, &mut App) -> Option<Task<()>> + 'static,
    ) -> Self {
        self.prepare = Some(Rc::new(prepare));
        self
    }
}

impl Styled for ContextMenu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ContextMenu {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = popup_state(&self.id, window, cx);
        let layer = layer(&state, Surface::ContextMenu, Align::Start, cx);
        let bounds = state.read(cx).owner_bounds.clone();
        let (build, prepare) = (self.build, self.prepare);
        let open = move |position, pressed, window: &mut Window, cx: &mut App| {
            let menu = build(Menu::new(window, cx), window, cx);
            open_menu(&state, menu, Place::At(position), pressed, window, cx);
        };
        let open = Rc::new(
            move |position, pressed, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                let prepared = prepare.as_ref().and_then(|prepare| prepare(window, cx));
                let Some(prepared) = prepared else {
                    return open(position, pressed, window, cx);
                };
                let open = open.clone();
                window
                    .spawn(cx, async move |cx| {
                        prepared.await;
                        // The button is up again by now.
                        cx.update(|window, cx| open(position, None, window, cx))
                    })
                    .detach_and_log_err(cx);
            },
        );
        let mut area = ControlStyle::new(self.style).apply_rest(div().id(self.id));
        area = area
            .on_mouse_down(MouseButton::Right, {
                let open = open.clone();
                move |event, window, cx| {
                    open(event.position, Some(MouseButton::Right), window, cx);
                }
            })
            .on_action({
                let bounds = bounds.clone();
                move |_: &ShowContextMenu, window, cx| {
                    let inset = point(WINDOW_MARGIN, WINDOW_MARGIN);
                    open(bounds.get().origin + inset, None, window, cx);
                }
            });
        area.child(
            gpui::canvas(move |area, _, _| bounds.set(area), |_, (), _, _| {})
                .absolute()
                .inset_0(),
        )
        .children(self.children)
        .children(layer)
    }
}
