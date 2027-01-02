use gpui::{
    Action, AnyElement, App, Div, Fill, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Size, Styled, Window, div, prelude::FluentBuilder, px, size,
};
use language::{Text, tr};
use markdown_ui::{
    NoteMode,
    actions::{ToggleReading, ToggleSource},
};
use theme::Hook;
use ui::{
    Button, ButtonVariant, IconName, Popover, ThemeContext, WindowSide, has_picture, rems_from_px,
    title_bar_area, traffic_lights, window_buttons, window_buttons_width,
};

use super::{
    Workspace,
    page_shape::inner_corner,
    sidebars::{SIDEBAR_PADDING, SidebarView},
};
use crate::{
    actions::{
        CloseWindow, CopyPath, Duplicate, GoBack, GoForward, MoveToTrash, OpenSettings, Rename,
        RevealInFinder, SearchVault, SplitDown, SplitRight, ToggleRightSidebar, ToggleSidebar,
        ToggleWritingMode,
    },
    commands::Commands,
    history::Step,
    look,
    pane_tree::PaneId,
};

/// The height of the row at the top of a page, which takes the place of a title bar.
pub(crate) const TOP_BAR_HEIGHT: Pixels = px(38.);
/// The space at the ends of that row.
pub(crate) const TOP_BAR_PADDING: Pixels = px(16.);
/// The space before the first button of the window, over the icons of the sidebar.
const LEAD_PADDING: Pixels = px(15.);
const BUTTON_GAP: f32 = 4.;
/// The space between those buttons and the page around them.
const AFTER_LEAD: Pixels = px(8.);
/// The least space before the first tab, which keeps it off the curve of the page.
const BEFORE_TABS: Pixels = px(8.);
/// What the pointer can always take to move the window.
const LEAST_FREE: Pixels = px(32.);
const MORE_LABEL: Text = tr!("More Actions");

/// What stands before and after the tabs.
#[derive(Default)]
pub(crate) struct Ends {
    /// The room at the start for the buttons at the corner of the window, which are not in the row.
    pub start: Pixels,
    /// Whether the page is not behind those buttons, and so neither is the background of the row.
    pub has_notch: bool,
    /// How round the page is at the start of the row.
    pub radius: Pixels,
    pub end: Vec<AnyElement>,
}

/// The row at the top of a pane. It moves the window where it is at the window's top edge.
pub(crate) fn top_bar(ends: Ends, tabs: Option<AnyElement>, is_window_top: bool, cx: &App) -> Div {
    let (notch, radius) = (ends.has_notch.then_some(ends.start), ends.radius);
    beside_notch(notch, radius, bar(ends, tabs, is_window_top, cx))
}

/// The row of a window with one pane.
pub(super) fn window_bar(ends: Ends, tabs: Option<AnyElement>, cx: &App) -> Div {
    let (notch, radius) = (ends.has_notch.then_some(ends.start), ends.radius);
    let bar = bar(ends, tabs, true, cx);
    beside_notch(notch, radius, cx.theme().refine(bar, Hook::AppTitlebar))
}

fn beside_notch(notch: Option<Pixels>, radius: Pixels, mut bar: Div) -> Div {
    let Some(width) = notch else {
        return bar.flex_none();
    };
    let background = bar.style().background.clone();
    let corner = background.map(|Fill::Color(background)| {
        inner_corner(background, size(width, TOP_BAR_HEIGHT), radius)
    });
    div()
        .flex()
        .flex_none()
        .child(
            title_bar_area()
                .relative()
                .flex_none()
                .w(width)
                .children(corner),
        )
        .child(bar.flex_1().min_w_0())
}

fn bar(ends: Ends, tabs: Option<AnyElement>, is_window_top: bool, cx: &App) -> Div {
    let room = if ends.has_notch {
        Pixels::ZERO
    } else {
        ends.start
    };
    let free = if is_window_top {
        title_bar_area()
    } else {
        div()
    };
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(4.))
        .h(TOP_BAR_HEIGHT)
        .pl((TOP_BAR_PADDING - ends.start).max(BEFORE_TABS))
        .pr(TOP_BAR_PADDING)
        .rounded_tl(ends.radius)
        .when(tabs.is_some(), |bar| bar.bg(cx.theme().colors.tab_bar))
        // A click leaves the keyboard with the note, as in the title bars of the system.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .when(room > Pixels::ZERO, |bar| {
            bar.child(title_bar_area().flex_none().h_full().w(room))
        })
        .children(tabs.map(|tabs| div().debug_selector(|| "tabs".into()).min_w_0().child(tabs)))
        .child(free.flex_1().min_w(LEAST_FREE).h_full())
        .children(ends.end)
}

fn button(id: &'static str, icon: IconName, action: &dyn Action, cx: &App) -> AnyElement {
    let button = Button::icon_only(id, icon, Commands::label(action, cx));
    div()
        .debug_selector(|| id.into())
        .flex_none()
        .child(button.action(action.boxed_clone()))
        .into_any_element()
}

fn buttons_of_window(side: WindowSide, window: &Window, cx: &App) -> Option<Div> {
    let close = |window: &mut Window, cx: &mut App| {
        window.dispatch_action(Box::new(CloseWindow), cx);
    };
    window_buttons(side, close, window, cx)
}

impl Workspace {
    /// The row over the left sidebar. The buttons at its start are those of
    /// [`render_lead`](Self::render_lead).
    pub(super) fn render_sidebar_bar(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let lead = self.lead_end(window, cx) - SIDEBAR_PADDING;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(BUTTON_GAP))
            .h(TOP_BAR_HEIGHT)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(title_bar_area().flex_none().h_full().w(lead))
            .child(title_bar_area().flex_1().h_full())
            .children(self.render_view_menu(cx))
    }

    /// The least width of that row.
    pub(super) fn sidebar_bar_width(&self, window: &Window, cx: &App) -> Pixels {
        let metrics = &cx.theme().metrics;
        let menu = if self.has_view_menu(cx) {
            metrics.scaled(px(BUTTON_GAP)) + metrics.control_height
        } else {
            Pixels::ZERO
        };
        self.lead_end(window, cx) + menu + AFTER_LEAD
    }

    /// The buttons at the top left corner of the window. They lie over the sidebar and the page of
    /// the note, so that they stay in their place while one gives way to the other.
    pub(super) fn render_lead(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let step = |id: &'static str, icon, step, action: &dyn Action| {
            let button = Button::icon_only(id, icon, Commands::label(action, cx));
            let button = button.disabled(!self.history.can_go(step));
            div()
                .debug_selector(|| id.into())
                .flex_none()
                .child(button.action(action.boxed_clone()))
        };
        let has_app_buttons = self.has_app_buttons();
        div()
            .absolute()
            .top_0()
            .left(Self::lead_start(window))
            .h(TOP_BAR_HEIGHT)
            .flex()
            .items_center()
            .gap(rems_from_px(BUTTON_GAP))
            // The area that moves the window lies below.
            .occlude()
            // A click leaves the keyboard with the note.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .children(buttons_of_window(WindowSide::Left, window, cx))
            .when(has_app_buttons, |lead| {
                lead.child(step("back", IconName::ArrowLeft, Step::Back, &GoBack))
                    .child(step(
                        "forward",
                        IconName::ArrowRight,
                        Step::Forward,
                        &GoForward,
                    ))
                    .child(button("sidebar", IconName::PanelLeft, &ToggleSidebar, cx))
            })
    }

    fn has_app_buttons(&self) -> bool {
        !self.is_writing || self.left.is_open()
    }

    fn lead_start(window: &Window) -> Pixels {
        traffic_lights(window).max(LEAD_PADDING)
    }

    /// Where the buttons of [`render_lead`](Self::render_lead) end, from the left of the window.
    fn lead_end(&self, window: &Window, cx: &App) -> Pixels {
        const APP_BUTTONS: usize = 3;
        let metrics = &cx.theme().metrics;
        let gap = metrics.scaled(px(BUTTON_GAP));
        let of_window = window_buttons_width(WindowSide::Left, window, cx);
        let mut end = traffic_lights(window);
        if of_window > Pixels::ZERO {
            end = Self::lead_start(window) + of_window;
        }
        if self.has_app_buttons() {
            let start = if of_window > Pixels::ZERO {
                end + gap
            } else {
                Self::lead_start(window)
            };
            end = start + metrics.control_height * APP_BUTTONS + gap * (APP_BUTTONS - 1);
        }
        end
    }

    /// Chooses the view of the left sidebar while it has no button for each.
    fn render_view_menu(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        const ID: &str = "view-menu";
        if !self.has_view_menu(cx) {
            return None;
        }
        let views: Vec<SidebarView> = self.sidebar_views(cx);
        let button = Button::icon_only(ID, IconName::ListTree, tr!("Sidebar View"));
        let menu = Popover::menu(button, move |menu, _, _| {
            views.iter().fold(menu, |menu, view| {
                let title = match &view.badge {
                    Some(badge) => format!("{}, {badge}", view.title).into(),
                    None => view.title.clone(),
                };
                let item = ui::MenuItem::action(title, view.action.boxed_clone());
                menu.item(item.icon(view.icon).checked(view.is_shown))
            })
        });
        Some(div().debug_selector(|| ID.into()).child(menu))
    }

    /// What a pane has beside its tabs.
    pub(crate) fn ends_of(&self, pane: &PaneId, window: &Window, cx: &App) -> Ends {
        let top = self.layout.top_panes();
        let is_first = top.first().is_some_and(|first| *first == pane);
        Ends {
            start: if is_first {
                self.bar_start(window, cx)
            } else {
                Pixels::ZERO
            },
            has_notch: is_first && self.notch(window, cx).is_some(),
            radius: if is_first {
                self.bar_radius(window, cx)
            } else {
                Pixels::ZERO
            },
            end: match top.last() {
                Some(last) if *last == pane => self.bar_end(window, cx),
                _ => Vec::new(),
            },
        }
    }

    pub(crate) fn is_at_top(&self, pane: &PaneId) -> bool {
        self.layout.top_panes().contains(&pane)
    }

    pub(super) fn all_ends(&self, window: &Window, cx: &App) -> Ends {
        Ends {
            start: self.bar_start(window, cx),
            has_notch: self.notch(window, cx).is_some(),
            radius: self.bar_radius(window, cx),
            end: self.bar_end(window, cx),
        }
    }

    fn bar_radius(&self, window: &Window, cx: &App) -> Pixels {
        let radius = cx.theme().metrics.card_radius;
        match self.notch(window, cx) {
            Some(_) => radius,
            None => radius.min(self.page_left(window, cx)),
        }
    }

    /// The room in the first row of the page for what [`render_lead`](Self::render_lead) draws over it.
    fn bar_start(&self, window: &Window, cx: &App) -> Pixels {
        let end = self.lead_end(window, cx);
        if end == Pixels::ZERO {
            return Pixels::ZERO;
        }
        (end + AFTER_LEAD - self.page_left(window, cx)).max(Pixels::ZERO)
    }

    /// The corner that the page leaves to the buttons of the window, which then lie on what is
    /// behind the pages. A page that fills the window has them on itself, and so does one with
    /// something else painted over it, which cannot have such a shape.
    pub(super) fn notch(&self, window: &Window, cx: &App) -> Option<Size<Pixels>> {
        let width = self.bar_start(window, cx);
        let has_notch = width > Pixels::ZERO && self.has_sheets() && has_plain_page(cx);
        has_notch.then(|| size(width, TOP_BAR_HEIGHT))
    }

    /// Where the page of the note starts, from the left of the window.
    pub(super) fn page_left(&self, window: &Window, cx: &App) -> Pixels {
        if self.is_narrow {
            return Pixels::ZERO;
        }
        self.left_width(window, cx) * self.left.shown_part()
    }

    fn bar_end(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let mut end = Vec::new();
        if self.is_writing {
            let label = tr!("Leave Writing Mode");
            let leave = Button::new("leave-writing", label).variant(ButtonVariant::Ghost);
            let leave = leave.action(Box::new(ToggleWritingMode));
            let color = cx.theme().colors.text_secondary;
            end.push(div().text_color(color).child(leave).into_any_element());
        } else if self.is_split() || !self.pane().read(cx).is_empty() {
            end.push(self.render_more().into_any_element());
        }
        if !self.is_writing && self.right.has_panels() {
            let icon = IconName::PanelRight;
            end.push(button(
                "right-sidebar-button",
                icon,
                &ToggleRightSidebar,
                cx,
            ));
        }
        if !self.right.is_open() {
            end.extend(self.render_window_end(window, cx));
        }
        end
    }

    /// The buttons of the window for the page that is at its right edge.
    pub(super) fn render_window_end(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let buttons = buttons_of_window(WindowSide::Right, window, cx)?;
        Some(buttons.into_any_element())
    }

    fn render_more(&self) -> impl IntoElement + use<> {
        const ID: &str = "more";
        // A pane draws this itself while there are several, so it is read when the menu opens.
        let (pane, vault) = (self.pane().clone(), self.vault.clone());
        let button = Button::icon_only(ID, IconName::MoreHorizontal, MORE_LABEL);
        let menu = Popover::menu(button, move |menu, _, cx| {
            let shown = pane.read(cx);
            let file = shown.active_path().cloned();
            let mode = shown.active_note().and_then(|note| note.read(cx).mode(cx));
            let entries = more(file.is_some(), mode, cx).into_iter();
            let mut item = |action: &dyn Action| match &file {
                Some(file) => Commands::menu_item_for(action, file, &vault, cx),
                None => Commands::menu_item(action, cx),
            };
            entries.fold(menu, |menu, entry| match entry {
                MoreEntry::Action(action) => menu.item(item(&*action)),
                MoreEntry::Mode(label, action, is_shown) => {
                    menu.item(item(&*action).label(label).checked(is_shown))
                }
                MoreEntry::Submenu(title, actions) => menu.submenu(title, None, |menu| {
                    let actions = actions.iter();
                    actions.fold(menu, |menu, action| menu.item(item(&**action)))
                }),
                MoreEntry::Separator => menu.separator(),
            })
        });
        div().debug_selector(|| ID.into()).flex_none().child(menu)
    }
}

/// Whether nothing of the theme is painted over the page, which can then have any shape.
pub(super) fn has_plain_page(cx: &App) -> bool {
    !has_picture(Hook::AppMain, cx) && !look::has_own_page(cx)
}

/// A part of the menu with more actions.
enum MoreEntry {
    Action(Box<dyn Action>),
    /// A way to show the note, and whether it shows that way.
    Mode(Text, Box<dyn Action>, bool),
    Submenu(SharedString, Vec<Box<dyn Action>>),
    Separator,
}

fn more(has_file: bool, mode: Option<NoteMode>, cx: &App) -> Vec<MoreEntry> {
    fn group<const N: usize>(actions: [Box<dyn Action>; N]) -> Vec<MoreEntry> {
        actions.into_iter().map(MoreEntry::Action).collect()
    }
    let mut groups = vec![
        group([Box::new(SearchVault)]),
        group([
            Box::new(SplitRight),
            Box::new(SplitDown),
            Box::new(ToggleWritingMode),
        ]),
    ];
    if let Some(mode) = mode {
        groups.push(vec![
            MoreEntry::Mode(
                tr!("Reading View"),
                Box::new(ToggleReading),
                mode == NoteMode::Reading,
            ),
            MoreEntry::Mode(
                tr!("Source Mode"),
                Box::new(ToggleSource),
                mode == NoteMode::Source,
            ),
        ]);
        groups.push(of_note(cx));
    }
    if has_file {
        groups.push(group([
            Box::new(Rename),
            Box::new(Duplicate),
            Box::new(RevealInFinder),
            Box::new(CopyPath),
        ]));
        groups.push(group([Box::new(MoveToTrash)]));
    }
    groups.push(group([Box::new(OpenSettings)]));
    let mut entries = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !entries.is_empty() {
            entries.push(MoreEntry::Separator);
        }
        entries.extend(group);
    }
    entries
}

/// What features do with the open note.
fn of_note(cx: &App) -> Vec<MoreEntry> {
    let mut entries = Vec::new();
    for commands in Commands::in_more_menu(cx) {
        for command in commands {
            let action = command.action().boxed_clone();
            match (command.submenu_title(), entries.last_mut()) {
                (Some(title), Some(MoreEntry::Submenu(last, actions))) if *last == title => {
                    actions.push(action);
                }
                (Some(title), _) => entries.push(MoreEntry::Submenu(title, vec![action])),
                (None, _) => entries.push(MoreEntry::Action(action)),
            }
        }
    }
    entries
}
