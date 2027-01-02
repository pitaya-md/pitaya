//! A long note that scrolls, with the system's menu, alert and popover.
//!
//! `cargo run -p native_ui --example surfaces [how far the note is scrolled] [dark] [quiet]`
//!
//! `quiet` leaves the focus where it is.

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, Entity, Hsla, InteractiveElement, IntoElement,
    KeyBinding, Keystroke, MouseButton, MouseDownEvent, ParentElement, Pixels, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, TaskExt as _,
    TitlebarOptions, Window, WindowAppearance, WindowBounds, WindowOptions, actions, div, hsla,
    point, prelude::FluentBuilder, px, rgb, size,
};
use icons::IconName;
use native_ui::{
    Alert, AlertButton, Backdrop, BackdropStyle, ButtonRole, Menu, MenuEntry, MenuItem, MenuPlace,
};

struct Surfaces {
    backdrop: Entity<Backdrop>,
    scroll: ScrollHandle,
    log: Vec<SharedString>,
    ticks: usize,
}

fn menu() -> Menu {
    let item = |id, label: &'static str, icon: IconName, keys: Option<&'static str>| MenuItem {
        id,
        label: label.into(),
        icon: Some(icon),
        shortcut: keys.and_then(|keys| Keystroke::parse(keys).ok()),
        is_checked: id == 2,
        is_enabled: id != 3,
    };
    let more = Menu {
        entries: vec![MenuEntry::Item(item(5, "As PDF", IconName::FileText, None))],
    };
    Menu {
        entries: vec![
            MenuEntry::Item(item(0, "New Note", IconName::PencilLine, Some("cmd-n"))),
            MenuEntry::Item(item(1, "Rename", IconName::Pencil, Some("enter"))),
            MenuEntry::Separator,
            MenuEntry::Heading("Show".into()),
            MenuEntry::Item(item(2, "Backlinks", IconName::Link, None)),
            MenuEntry::Item(item(3, "Graph", IconName::Network, None)),
            MenuEntry::Submenu {
                label: "Export".into(),
                icon: Some(IconName::ArrowUpRight),
                menu: more,
            },
            MenuEntry::Separator,
            MenuEntry::Item(item(
                4,
                "Move to Trash",
                IconName::Trash,
                Some("cmd-backspace"),
            )),
        ],
    }
}

fn alert() -> Alert {
    let button = |label: &'static str, role| AlertButton {
        label: label.into(),
        role,
    };
    Alert {
        title: "Delete “Garden”?".into(),
        message: "The note and its attachments move to the trash.".into(),
        buttons: vec![
            button("Delete", ButtonRole::Destructive),
            button("Cancel", ButtonRole::Cancel),
        ],
    }
}

impl Surfaces {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        let scrolled = std::env::args()
            .nth(1)
            .and_then(|scrolled| scrolled.parse().ok());
        scroll.set_offset(point(px(0.0), px(-scrolled.unwrap_or(0.0))));
        let backdrop = cx.new(|cx| Backdrop::new(backdrop_style(window), window, cx));
        cx.observe_window_appearance(window, |this, window, cx| {
            let style = backdrop_style(window);
            this.backdrop
                .update(cx, |backdrop, cx| backdrop.set_style(style, window, cx));
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                let tick = std::time::Duration::from_millis(100);
                cx.background_executor().timer(tick).await;
                let ticked = this.update(cx, |this, cx| {
                    this.ticks += 1;
                    cx.notify();
                });
                if ticked.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            backdrop,
            scroll,
            log: Vec::new(),
            ticks: 0,
        }
    }

    fn say(&mut self, line: String, cx: &mut Context<Self>) {
        println!("{} {line}", self.ticks);
        self.log.push(line.into());
        cx.notify();
    }

    fn report(&self, name: &'static str, answer: Task<Option<usize>>, cx: &mut Context<Self>) {
        println!("{} {name} opens", self.ticks);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| this.say(format!("{name} {answer:?}"), cx))
                .ok();
        })
        .detach();
    }
}

const TITLE_BAR_HEIGHT: Pixels = px(28.0);
const SIDEBAR_WIDTH: Pixels = px(200.0);
const PARAGRAPH: &str = "The beds by the wall get the sun until four, so the tomatoes went there \
and the salad moved under the pear tree. The colors here only show what the glass picks up.";

impl Render for Surfaces {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = is_dark(window);
        let page = page_color(is_dark);
        let text = rgb(if is_dark { 0xe8e8e8 } else { 0x1d1d1f });
        let press = |id: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(id)
                .px(px(12.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(hsla(0.0, 0.0, 0.5, 0.2))
                .child(id)
        };
        let paragraphs = (0..60).map(|index| {
            let hue = index as f32 / 12.0 % 1.0;
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().text_size(px(20.0)).child(format!("Bed {index}")))
                .child(PARAGRAPH)
                .when(index % 3 == 0, |paragraph| {
                    paragraph.child(
                        div()
                            .h(px(60.0))
                            .rounded(px(8.0))
                            .bg(hsla(hue, 0.7, 0.55, 1.0)),
                    )
                })
        });
        let note = div()
            .id("note")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let place = MenuPlace::At(event.position);
                    let pressed = Some(MouseButton::Right);
                    let answer = native_ui::show_menu(&menu(), place, pressed, window, cx);
                    this.report("menu", answer, cx);
                }),
            )
            .child(
                div()
                    .pt(TITLE_BAR_HEIGHT)
                    .px(px(32.0))
                    .pb(px(32.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(format!("ticks {}", self.ticks))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(press("menu").on_click(cx.listener(
                                |this, event: &ClickEvent, window, cx| {
                                    let place = MenuPlace::At(event.position());
                                    let answer =
                                        native_ui::show_menu(&menu(), place, None, window, cx);
                                    this.report("menu", answer, cx);
                                },
                            )))
                            .child(press("alert").on_click(cx.listener(|this, _, window, cx| {
                                let answer = native_ui::show_alert(&alert(), window, cx);
                                this.report("alert", answer, cx);
                            })))
                            .child(press("popover").on_click(cx.listener(
                                |this, event: &ClickEvent, window, cx| {
                                    let anchor =
                                        Bounds::new(event.position(), size(px(1.0), px(1.0)));
                                    let answer =
                                        native_ui::show_popover(&alert(), anchor, window, cx);
                                    this.report("popover", answer, cx);
                                },
                            ))),
                    )
                    .children(self.log.iter().rev().take(6).cloned())
                    .children(paragraphs),
            );
        let sidebar = div()
            .relative()
            .flex_none()
            .h_full()
            .w(SIDEBAR_WIDTH)
            .child(self.backdrop.clone())
            .child(
                div()
                    .id("sidebar")
                    .overflow_y_scroll()
                    .occlude()
                    .absolute()
                    .inset_0()
                    .pt(TITLE_BAR_HEIGHT)
                    .px(px(16.0))
                    .children((0..40).map(|index| format!("Note {index}"))),
            );
        div()
            .flex()
            .size_full()
            .text_color(text)
            .text_size(px(14.0))
            .child(sidebar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(page)
                    .child(note),
            )
    }
}

fn is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn page_color(is_dark: bool) -> Hsla {
    rgb(if is_dark { 0x1e1e1e } else { 0xfcfcfb }).into()
}

fn backdrop_style(window: &Window) -> BackdropStyle {
    let is_dark = is_dark(window);
    BackdropStyle {
        window: page_color(is_dark),
        color: page_color(is_dark).into(),
        corner_radius: px(0.0),
        is_dark,
    }
}

actions!(surfaces, [NewNote, FindNote, Quit]);

fn set_menu_bar(cx: &App) {
    let menu = |name: &'static str, items| gpui::Menu {
        name: name.into(),
        items,
        disabled: false,
    };
    let menus = vec![
        menu("Surfaces", vec![gpui::MenuItem::action("Quit", Quit)]),
        menu(
            "File",
            vec![
                gpui::MenuItem::action("New Note", NewNote),
                gpui::MenuItem::action("Find Note…", FindNote),
            ],
        ),
    ];
    let icons = [
        ("New Note", IconName::PencilLine),
        ("Find Note…", IconName::Search),
    ]
    .map(|(label, icon)| (label.into(), icon));
    native_ui::set_menu_bar(menus, &icons, "Window".into(), cx);
}

fn main() {
    gpui_platform::application().run(|cx| {
        native_ui::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-n", NewNote, None),
            KeyBinding::new("cmd-o", FindNote, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
        cx.on_action(|_: &NewNote, _| println!("menu bar new note"));
        cx.on_action(|_: &FindNote, _| println!("menu bar find note"));
        cx.on_action(|_: &Quit, cx| cx.quit());
        set_menu_bar(cx);
        let has_argument = |name: &str| std::env::args().any(|argument| argument == name);
        let is_quiet = has_argument("quiet");
        if has_argument("dark") {
            cx.set_window_appearance(Some(WindowAppearance::Dark));
        }
        println!("{:?}", native_ui::settings(cx));
        let options = WindowOptions {
            window_background: native_ui::settings(cx).material.window_background(),
            window_bounds: Some(WindowBounds::centered(None, size(px(820.0), px(560.0)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("Surfaces".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            focus: !is_quiet,
            ..WindowOptions::default()
        };
        cx.open_window(options, |window, cx| cx.new(|cx| Surfaces::new(window, cx)))
            .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        if !is_quiet {
            cx.activate(true);
        }
    });
}
