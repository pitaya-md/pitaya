use std::rc::Rc;

use gpui::{
    Action, App, Context, DismissEvent, Div, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, Keystroke, ParentElement, Pixels,
    Render, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};
use language::tr;

use crate::active_theme::StylesContext;
use crate::{
    ActiveTheme, Confirm, ControlStyle, Icon, IconName, IconSize, KeybindingHint, Label,
    SelectFirst, SelectLast, SelectNext, SelectPrevious, Separator, ThemeContext, Tone, actions,
    rems_from_px,
};

pub(crate) struct Styles {
    rest: ControlStyle,
    highlighted: ControlStyle,
    destructive: ControlStyle,
    destructive_highlighted: ControlStyle,
}

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        let colors = &theme.colors;
        let item = |color| {
            StyleRefinement::default()
                .rounded(theme.metrics.row_radius)
                .text_color(color)
        };
        let styles = |color, highlight| {
            let rest = ControlStyle::new(item(color));
            let highlighted = ControlStyle::new(item(color).bg(highlight));
            let highlighted = highlighted.apart_from(&rest, theme);
            (rest, highlighted)
        };
        let (rest, highlighted) = styles(colors.text, colors.menu_hover);
        let (destructive, destructive_highlighted) = styles(colors.error_text, colors.error_subtle);
        Self {
            rest,
            highlighted,
            destructive,
            destructive_highlighted,
        }
    }
}

pub(crate) type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

enum Command {
    Action(Box<dyn Action>),
    Handler(Handler),
}

pub struct MenuItem {
    label: SharedString,
    icon: Option<IconName>,
    command: Command,
    is_checked: Option<bool>,
    is_disabled: bool,
    is_destructive: bool,
}

impl MenuItem {
    /// An item that runs `action` where the focus was before the menu opened. It shows the
    /// action's keys.
    pub fn action(label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        Self::with_command(label, Command::Action(action))
    }

    pub fn new(
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::with_command(label, Command::Handler(Rc::new(handler)))
    }

    fn with_command(label: impl Into<SharedString>, command: Command) -> Self {
        Self {
            label: label.into(),
            icon: None,
            command,
            is_checked: None,
            is_disabled: false,
            is_destructive: false,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn checked(mut self, is_checked: bool) -> Self {
        self.is_checked = Some(is_checked);
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    /// Marks an item that deletes something.
    pub fn destructive(mut self) -> Self {
        self.is_destructive = true;
        self
    }

    /// What the item does, unless it is disabled.
    fn handler(&self) -> Option<Handler> {
        if self.is_disabled {
            return None;
        }
        Some(match &self.command {
            Command::Handler(handler) => handler.clone(),
            Command::Action(action) => {
                let action = action.boxed_clone();
                Rc::new(move |window, cx| window.dispatch_action(action.boxed_clone(), cx))
            }
        })
    }
}

struct Submenu {
    label: SharedString,
    icon: Option<IconName>,
    menu: Menu,
}

enum Entry {
    Item(MenuItem),
    Submenu(Submenu),
    Heading(SharedString),
    Separator,
}

/// The content of a dropdown or context menu. [`Popover::menu`](crate::Popover::menu) and
/// [`ContextMenu`](crate::ContextMenu) make one each time they open.
pub struct Menu {
    entries: Vec<Entry>,
    /// Where actions run, which is also what decides their keys.
    target: Option<FocusHandle>,
}

impl Menu {
    pub(crate) fn new(window: &Window, cx: &App) -> Self {
        Self {
            entries: Vec::new(),
            target: window.focused(cx),
        }
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(item));
        self
    }

    /// An entry that opens the menu that `build` makes.
    pub fn submenu(
        mut self,
        label: impl Into<SharedString>,
        icon: Option<IconName>,
        build: impl FnOnce(Self) -> Self,
    ) -> Self {
        let menu = build(Self {
            entries: Vec::new(),
            target: self.target.clone(),
        });
        self.entries.push(Entry::Submenu(Submenu {
            label: label.into(),
            icon,
            menu,
        }));
        self
    }

    pub fn heading(mut self, heading: impl Into<SharedString>) -> Self {
        self.entries.push(Entry::Heading(heading.into()));
        self
    }

    pub fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    fn binding(&self, item: &MenuItem, window: &Window) -> Option<KeyBinding> {
        let Command::Action(action) = &item.command else {
            return None;
        };
        match &self.target {
            Some(target) => window.highest_precedence_binding_for_action_in(&**action, target),
            None => window.highest_precedence_binding_for_action(&**action),
        }
    }

    /// The menu for the system to show. The id of an item is its place among all items, with those
    /// of the submenus where they are.
    pub(crate) fn system_menu(&self, window: &Window) -> native_ui::Menu {
        self.system_menu_from(&mut 0, window)
    }

    fn system_menu_from(&self, next_id: &mut usize, window: &Window) -> native_ui::Menu {
        let entry = |entry: &Entry| match entry {
            Entry::Heading(heading) => native_ui::MenuEntry::Heading(heading.clone()),
            Entry::Separator => native_ui::MenuEntry::Separator,
            Entry::Submenu(submenu) => native_ui::MenuEntry::Submenu {
                label: submenu.label.clone(),
                icon: submenu.icon,
                menu: submenu.menu.system_menu_from(next_id, window),
            },
            Entry::Item(item) => {
                let id = *next_id;
                *next_id += 1;
                native_ui::MenuEntry::Item(native_ui::MenuItem {
                    id,
                    label: item.label.clone(),
                    icon: item.icon,
                    shortcut: self.binding(item, window).and_then(shortcut),
                    is_checked: item.is_checked == Some(true),
                    is_enabled: !item.is_disabled,
                })
            }
        };
        native_ui::Menu {
            entries: self.entries.iter().map(entry).collect(),
        }
    }

    /// What the item with this id in the menu of the system does, unless it is disabled.
    pub(crate) fn command(&self, id: usize) -> Option<Handler> {
        self.items().nth(id)?.handler()
    }

    fn items(&self) -> Box<dyn Iterator<Item = &MenuItem> + '_> {
        Box::new(self.entries.iter().flat_map(|entry| match entry {
            Entry::Item(item) => Box::new(std::iter::once(item)),
            Entry::Submenu(submenu) => submenu.menu.items(),
            Entry::Heading(_) | Entry::Separator => Box::new(std::iter::empty()),
        }))
    }

    /// The label of the entry at `index`, when it can be chosen.
    fn choice(&self, index: usize) -> Option<&SharedString> {
        match self.entries.get(index)? {
            Entry::Item(item) => (!item.is_disabled).then_some(&item.label),
            Entry::Submenu(submenu) => Some(&submenu.label),
            Entry::Heading(_) | Entry::Separator => None,
        }
    }

    /// How high the rows of a menu that only has items are, before they scroll.
    pub(crate) fn height_of_choices(&self, window: &Window) -> Pixels {
        let rows = (self.entries.len() as f32).min(MOST_CHOICES);
        rems_from_px(ROW_HEIGHT * rows).to_pixels(window.rem_size())
    }

    fn checked(&self) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| matches!(entry, Entry::Item(item) if item.is_checked == Some(true)))
    }

    fn first_choice(&self) -> Option<usize> {
        (0..self.entries.len()).find(|index| self.choice(*index).is_some())
    }
}

/// The keys that a menu of the system can show, which is one press and not a sequence.
fn shortcut(binding: KeyBinding) -> Option<Keystroke> {
    match binding.keystrokes() {
        [keystroke] => Some(keystroke.inner().clone()),
        _ => None,
    }
}

/// A menu where the system has none for the app. A submenu opens in the place of the menu it is in.
pub(crate) struct MenuView {
    menu: Menu,
    /// Where the submenu that shows is, from the outer menu inwards.
    opened: Vec<usize>,
    highlighted: Option<usize>,
    room: Option<Room>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

/// What the button leaves to the menu that chooses its value.
#[derive(Clone, Copy)]
pub(crate) struct Room {
    /// How wide the button is.
    pub(crate) narrowest: Pixels,
    pub(crate) highest: Pixels,
}

/// The half row says that more follow.
const MOST_CHOICES: f32 = 12.5;
const ROW_HEIGHT: f32 = 28.0;

impl MenuView {
    /// The keyboard starts on the first item. The mouse starts on none.
    pub(crate) fn new(menu: Menu, window: &Window, cx: &mut App) -> Self {
        let first = menu.first_choice();
        Self {
            menu,
            opened: Vec::new(),
            highlighted: first.filter(|_| window.last_input_was_keyboard()),
            room: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    /// A menu that starts on the checked item.
    pub(crate) fn choices(menu: Menu, room: Room, window: &Window, cx: &mut App) -> Self {
        let checked = menu.checked();
        let mut this = Self::new(menu, window, cx);
        this.room = Some(room);
        if let Some(checked) = checked {
            this.scroll.scroll_to_item(checked);
            this.highlighted = this.highlighted.map(|_| checked);
        }
        this
    }

    /// The submenu that shows, or the menu itself.
    fn shown(&self) -> &Menu {
        self.submenus().last().map_or(&self.menu, |open| &open.menu)
    }

    fn submenus(&self) -> impl Iterator<Item = &Submenu> {
        let mut menu = &self.menu;
        self.opened.iter().map_while(move |index| {
            let Some(Entry::Submenu(submenu)) = menu.entries.get(*index) else {
                return None;
            };
            menu = &submenu.menu;
            Some(submenu)
        })
    }

    fn open(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        self.opened.push(index);
        self.scroll.scroll_to_item(0);
        let first = self.shown().first_choice();
        self.highlighted = first.filter(|_| window.last_input_was_keyboard());
        cx.notify();
    }

    /// Goes back to the menu that the submenu is in.
    fn go_back(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(index) = self.opened.pop() {
            self.scroll.scroll_to_item(index);
            self.highlighted = window.last_input_was_keyboard().then_some(index);
            cx.notify();
        }
    }

    fn highlight(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if self.highlighted != index {
            self.highlighted = index;
            cx.notify();
        }
    }

    /// Highlights the first of `candidates` that can be chosen and whose label `is_wanted`.
    fn highlight_first(
        &mut self,
        mut candidates: impl Iterator<Item = usize>,
        is_wanted: impl Fn(&SharedString) -> bool,
        cx: &mut Context<Self>,
    ) {
        let found = candidates.find(|index| self.shown().choice(*index).is_some_and(&is_wanted));
        if let Some(index) = found {
            // The way back is a row too.
            let back = usize::from(!self.opened.is_empty());
            self.scroll.scroll_to_item(index + back);
            self.highlight(found, cx);
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.highlighted.map_or(0, |index| index + 1);
        self.highlight_first(
            (start..self.shown().entries.len()).chain(0..start),
            |_| true,
            cx,
        );
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.highlighted.unwrap_or(0);
        let wrapped = (start..self.shown().entries.len()).rev();
        self.highlight_first((0..start).rev().chain(wrapped), |_| true, cx);
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.highlight_first(0..self.shown().entries.len(), |_| true, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.highlight_first((0..self.shown().entries.len()).rev(), |_| true, cx);
    }

    /// The arrows go into submenus and out of them. A letter goes to the next entry that starts
    /// with it.
    fn press(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        match (keystroke.key.as_str(), self.highlighted) {
            ("left", _) => return self.go_back(window, cx),
            ("right", Some(index)) => {
                if matches!(self.shown().entries.get(index), Some(Entry::Submenu(_))) {
                    self.open(index, window, cx);
                }
                return;
            }
            _ => {}
        }
        let Some(typed) = keystroke.key_char.as_ref().map(|text| text.to_lowercase()) else {
            return;
        };
        let start = self.highlighted.map_or(0, |index| index + 1);
        let candidates = (start..self.shown().entries.len()).chain(0..start);
        let is_wanted = |label: &SharedString| label.to_lowercase().starts_with(&typed);
        self.highlight_first(candidates, is_wanted, cx);
    }

    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.highlighted {
            self.run(index, window, cx);
        }
    }

    /// Opens a submenu, or runs an item. The command runs after the menu has closed, when the focus
    /// is back where it was.
    fn run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let item = match self.shown().entries.get(index) {
            Some(Entry::Submenu(_)) => return self.open(index, window, cx),
            Some(Entry::Item(item)) => item,
            Some(Entry::Heading(_) | Entry::Separator) | None => return,
        };
        let Some(command) = item.handler() else {
            return;
        };
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| command(window, cx));
    }
}

impl MenuView {
    /// The row of an entry, which the mouse highlights and chooses unless it is disabled.
    fn row(
        &self,
        index: usize,
        label: &SharedString,
        is_destructive: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let styles = cx.styles();
        let is_highlighted = self.highlighted == Some(index);
        let style = match (is_destructive, is_highlighted) {
            (false, false) => &styles.menu.rest,
            (false, true) => &styles.menu.highlighted,
            (true, false) => &styles.menu.destructive,
            (true, true) => &styles.menu.destructive_highlighted,
        };
        style
            .apply_rest(div().id(index))
            .flex()
            .items_center()
            .gap(rems_from_px(8.0))
            .flex_none()
            .h(rems_from_px(ROW_HEIGHT))
            .px(rems_from_px(8.0))
            .aria_label(label.clone())
            .when(is_highlighted, |row| row.aria_active_descendant())
            .when(self.shown().choice(index).is_some(), |row| {
                row.on_mouse_move(cx.listener(move |this, _, _, cx| {
                    this.highlight(Some(index), cx);
                }))
                .on_hover(cx.listener(move |this, is_hovered, _, cx| {
                    if !is_hovered && this.highlighted == Some(index) {
                        this.highlight(None, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.run(index, window, cx)))
            })
    }
}

fn icon_slot(icon: Option<IconName>, color: Hsla) -> Div {
    div()
        .flex_none()
        .size(IconSize::Small.rems())
        .children(icon.map(|icon| Icon::new(icon).color(color)))
}

fn row_label(label: SharedString) -> Div {
    div().flex_1().min_w_0().child(Label::new(label))
}

impl EventEmitter<DismissEvent> for MenuView {}

impl Focusable for MenuView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let shown = self.shown();
        let has_icons = shown.entries.iter().any(|entry| match entry {
            Entry::Item(item) => item.icon.is_some(),
            Entry::Submenu(submenu) => submenu.icon.is_some(),
            Entry::Heading(_) | Entry::Separator => false,
        });
        let entries: Vec<_> = shown
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| match entry {
                Entry::Separator => div()
                    .py(rems_from_px(4.0))
                    .px(rems_from_px(8.0))
                    .child(Separator::horizontal())
                    .into_any_element(),
                Entry::Heading(heading) => div()
                    .px(rems_from_px(8.0))
                    .pt(rems_from_px(6.0))
                    .pb(rems_from_px(3.0))
                    .text_size(theme.metrics.font_size - px(1.0))
                    .text_color(theme.colors.text_muted)
                    .child(heading.clone())
                    .into_any_element(),
                Entry::Submenu(submenu) => {
                    let color = theme.colors.text_muted;
                    self.row(index, &submenu.label, false, cx)
                        .role(Role::MenuItem)
                        .aria_expanded(false)
                        .when(has_icons, |row| row.child(icon_slot(submenu.icon, color)))
                        .child(row_label(submenu.label.clone()))
                        .child(Icon::new(IconName::ChevronRight).color(color))
                        .into_any_element()
                }
                Entry::Item(item) => {
                    let binding = shown.binding(item, window);
                    let hint = binding.map(|binding| KeybindingHint::new(&binding, cx));
                    let is_checked = item.is_checked == Some(true);
                    let check = Icon::new(IconName::Check).size(IconSize::Small);
                    let icon_color = if item.is_destructive {
                        Tone::Error.color(&theme)
                    } else {
                        theme.colors.text_muted
                    };
                    self.row(index, &item.label, item.is_destructive, cx)
                        .role(if item.is_checked.is_some() {
                            Role::MenuItemCheckBox
                        } else {
                            Role::MenuItem
                        })
                        .when_some(item.is_checked, |row, is_checked| {
                            row.aria_toggled(is_checked.into())
                        })
                        .when_some(hint.as_ref(), |row, hint| {
                            row.aria_keyshortcuts(hint.keys().clone())
                        })
                        .when(item.is_disabled, |row| row.opacity(0.45))
                        .when(has_icons, |row| row.child(icon_slot(item.icon, icon_color)))
                        .child(row_label(item.label.clone()))
                        .children(hint.map(|hint| div().pl(rems_from_px(16.0)).child(hint)))
                        .when(is_checked, |row| row.child(check))
                        .into_any_element()
                }
            })
            .collect();
        let back = self.submenus().last().map(|open| {
            let label = open.label.clone();
            cx.styles()
                .menu
                .rest
                .apply_rest(div().id("back"))
                .flex()
                .items_center()
                .gap(rems_from_px(8.0))
                .flex_none()
                .h(rems_from_px(ROW_HEIGHT))
                .px(rems_from_px(8.0))
                .role(Role::MenuItem)
                .aria_label(tr!("Back from {label}"))
                .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)))
                .child(icon_slot(
                    Some(IconName::ChevronLeft),
                    theme.colors.text_muted,
                ))
                .child(row_label(label))
        });

        let Room { narrowest, highest } = self.room.unwrap_or(Room {
            narrowest: Pixels::ZERO,
            highest: window.viewport_size().height - px(32.0),
        });

        div()
            .id("menu")
            .key_context(actions::MENU)
            .track_focus(&self.focus)
            .role(Role::Menu)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::confirm))
            .on_key_down(cx.listener(Self::press))
            .flex()
            .flex_col()
            .min_w(
                rems_from_px(180.0)
                    .to_pixels(window.rem_size())
                    .max(narrowest),
            )
            .max_w(
                rems_from_px(360.0)
                    .to_pixels(window.rem_size())
                    .max(narrowest),
            )
            .max_h(highest)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(back)
            .children(entries)
    }
}
