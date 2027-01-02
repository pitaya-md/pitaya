use std::{
    env,
    ops::Range,
    path::Path,
    rc::Rc,
    time::{Duration, SystemTime},
};

use gpui::{
    App, Context, Div, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Toggled, Window,
    div, prelude::FluentBuilder, px, uniform_list,
};
use jiff::Timestamp;
use language::tr;
use rustc_hash::FxHashSet;
use settings::ColorScheme;
use ui::{
    Button, ButtonVariant, Checkbox, ControlSize, Icon, IconName, Label, LabelSize, ListRow,
    RadioButton, Spinner, ThemeContext, Tone, rems_from_px,
};
use workspace::{AppStore, Commands};

use crate::{
    account::Door,
    after_opening::{AfterOpening, OBSIDIAN_SETTINGS},
    folder::{Contents, Item},
    motion::Screen,
    page::{Page, Stage, open},
    pieces::{
        TILE, WIDTH, day, field, form, frame, line, link, links, location, logo, main_button,
        named, note, option, picture, question, screen, shown, tile, way,
    },
};

const MOST_VAULTS: usize = 8;
const LIST_PADDING: Pixels = px(4.);
/// The half row says that more follow.
const MOST_ROWS: f32 = 8.5;

fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

fn opened_on(milliseconds: u64) -> String {
    let time = SystemTime::UNIX_EPOCH + Duration::from_millis(milliseconds);
    day(Timestamp::try_from(time).unwrap_or_default())
}

fn notes_of(count: usize) -> String {
    tr!(count, one: "{count} note", other: "{count} notes")
}

type Press = Box<dyn Fn(&mut Window, &mut App)>;

fn press(
    cx: &Context<Page>,
    act: impl Fn(&mut Page, &mut Window, &mut Context<Page>) + 'static,
) -> Press {
    let this = cx.weak_entity();
    Box::new(move |window, cx| {
        this.update(cx, |this, cx| act(this, window, cx)).ok();
    })
}

impl Page {
    fn start(&self, cx: &Context<Self>) -> Screen {
        if !Self::is_first(cx) {
            return self.vaults(cx);
        }
        if !Self::has_sync(cx) {
            return self.local(cx);
        }
        let sign_in = press(cx, |this, window, cx| this.enter(Door::Account, window, cx));
        let invitation = press(cx, |this, window, cx| {
            this.enter(Door::Invitation, window, cx);
        });
        let own_server = press(cx, |this, window, cx| this.enter(Door::Server, window, cx));
        let stay = press(cx, |this, _, cx| this.show(Stage::Local, cx));
        let icon = |icon, is_main| tile(icon, TILE, is_main, cx);
        self.question(
            screen(
                tr!("Welcome to Pitaya"),
                tr!("Your notes live in folders called vaults. How do you want to start?"),
            ),
            Some(logo()),
            cx,
        )
        .child(
            frame(cx)
                .child(way(
                    "start.from-account",
                    icon(IconName::User, true),
                    tr!("Sign in to my account"),
                    tr!("Open a vault from there or start another one"),
                    sign_in,
                    cx,
                ))
                .child(line(cx))
                .child(way(
                    "start.local",
                    icon(IconName::Laptop, false),
                    tr!("Use without an account"),
                    tr!("Create a vault or open a folder on this computer"),
                    stay,
                    cx,
                )),
        )
        .child(
            links()
                .child(link(
                    "start.invitation",
                    tr!("I have an invitation"),
                    invitation,
                ))
                .child(link("start.server", tr!("Use my own server"), own_server)),
        )
    }

    fn vaults(&self, cx: &Context<Self>) -> Screen {
        let vaults = AppStore::state(cx).vaults.iter().take(MOST_VAULTS);
        let rows = vaults.enumerate().map(|(index, vault)| {
            let folder = vault.path.clone();
            let parent = folder.parent().map(shown).unwrap_or_default();
            let day = Label::new(opened_on(vault.opened));
            ListRow::new(("vault", index), name_of(&folder))
                .icon(IconName::Folder)
                .detail(parent, Vec::new())
                .end(day.size(LabelSize::Small).tone(Tone::Secondary))
                .on_click(move |_, window, cx| {
                    open(folder.clone(), AfterOpening::default(), window, cx);
                })
        });
        let create = press(cx, |this, window, cx| this.start_creating(window, cx));
        let choose = press(cx, |this, window, cx| this.choose_folder(window, cx));
        let from_account = press(cx, |this, window, cx| this.enter(Door::Account, window, cx));
        let invitation = press(cx, |this, window, cx| {
            this.enter(Door::Invitation, window, cx);
        });
        let button = |id, label, variant, press: Press| {
            named(id).child(
                Button::new(id, label)
                    .variant(variant)
                    .on_click(move |_, window, cx| press(window, cx)),
            )
        };
        self.question(
            screen(
                tr!("Pick up where you left off"),
                tr!("Open a vault, or add another one."),
            ),
            Some(logo()),
            cx,
        )
        .child(frame(cx).p(LIST_PADDING).children(rows))
        .child(
            div()
                .mt(rems_from_px(14.))
                .flex()
                .gap(rems_from_px(8.))
                .child(button(
                    "start.create",
                    tr!("New Vault"),
                    ButtonVariant::Secondary,
                    create,
                ))
                .child(button(
                    "start.open",
                    tr!("Open Folder…"),
                    ButtonVariant::Ghost,
                    choose,
                )),
        )
        .when(Self::has_sync(cx), |screen| {
            screen.child(
                links()
                    .child(link(
                        "start.from-account",
                        tr!("Get a vault from my account"),
                        from_account,
                    ))
                    .child(link(
                        "start.invitation",
                        tr!("I have an invitation"),
                        invitation,
                    )),
            )
        })
    }

    fn local(&self, cx: &Context<Self>) -> Screen {
        let create = press(cx, |this, window, cx| this.start_creating(window, cx));
        let choose = press(cx, |this, window, cx| this.choose_folder(window, cx));
        let sign_in = press(cx, |this, window, cx| this.enter(Door::Account, window, cx));
        let icon = |icon| tile(icon, TILE, false, cx);
        self.question(
            screen(
                tr!("Start on this computer"),
                tr!("Everything stays here and works without the internet."),
            ),
            None,
            cx,
        )
        .child(
            frame(cx)
                .child(way(
                    "start.create",
                    icon(IconName::Plus),
                    tr!("Create a new vault"),
                    tr!("Start from nothing, with the name that you want"),
                    create,
                    cx,
                ))
                .child(line(cx))
                .child(way(
                    "start.open",
                    icon(IconName::Folder),
                    tr!("Open a folder of this computer"),
                    tr!("For notes and documents that you already have"),
                    choose,
                    cx,
                )),
        )
        .when(Self::has_sync(cx), |screen| {
            screen.child(links().child(link(
                "start.sign-in",
                tr!("Changed your mind? Sign in to my account"),
                sign_in,
            )))
        })
    }

    fn new_vault(&self, cx: &Context<Self>) -> Screen {
        let folder = self.parent.join(self.name.read(cx).text(cx).trim());
        let stays_here = self.account.is_none() && Self::is_first(cx) && Self::has_sync(cx);
        let create = press(cx, |this, window, cx| this.create(window, cx));
        let change = press(cx, |this, window, cx| this.choose_parent(window, cx));
        self.question(
            screen(
                tr!("Create your vault"),
                tr!("It is a normal folder. You can change its name and its place later."),
            ),
            Some(picture(IconName::Folder, true, cx)),
            cx,
        )
        .child(
            form()
                .child(
                    field(tr!("Name")).child(
                        div()
                            .debug_selector(|| "start.name".into())
                            .child(self.name.clone()),
                    ),
                )
                .child(field(tr!("Save in")).child(location(&folder, change, cx)))
                .when(!stays_here, |form| form.children(self.sync_choice(cx))),
        )
        .child(main_button("start.go", tr!("Create Vault"), true, create))
        .when(stays_here, |screen| {
            screen.child(note(tr!(
                "It stays only on this computer. You can turn on sync later."
            )))
        })
    }

    fn existing_folder(
        &self,
        folder: &Path,
        contents: Option<&Contents>,
        hidden: &FxHashSet<String>,
        uses_obsidian_settings: bool,
        cx: &Context<Self>,
    ) -> Screen {
        let name = name_of(folder);
        let Some(contents) = contents else {
            let spinner = Spinner::new("start.reading", tr!("Looking into the folder"));
            return self
                .question(screen(name, tr!("Looking into the folder.")), None, cx)
                .child(div().mt(rems_from_px(24.)).child(spinner))
                .waiting();
        };
        let (title, text) = if contents.items.is_empty() {
            (
                tr!("Open {name}"),
                tr!(
                    "There are no notes in it yet. Pitaya adds a small hidden folder for its \
                     settings."
                ),
            )
        } else {
            (
                tr!("What should show in {name}?"),
                tr!("The files stay where they are. This is only what the app shows."),
            )
        };
        let has_obsidian = contents.is_obsidian && Commands::get(OBSIDIAN_SETTINGS, cx).is_some();
        let this = cx.weak_entity();
        let toggle = move |is_on: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if let Stage::Folder {
                    uses_obsidian_settings,
                    ..
                } = &mut this.stage
                {
                    *uses_obsidian_settings = is_on;
                    cx.notify();
                }
            })
            .ok();
        };
        let obsidian = has_obsidian.then(|| {
            option(
                "start.obsidian",
                tr!("Import Obsidian vault"),
                tr!(
                    "Brings its look, templates, bookmarks and types of properties. Obsidian's \
                     own files do not change."
                ),
                uses_obsidian_settings,
                toggle,
                cx,
            )
        });
        let sync = (self.account.is_some() || !Self::is_first(cx))
            .then(|| self.sync_choice(cx))
            .flatten();
        let has_options = obsidian.is_some() || sync.is_some();
        let is_ready = contents.items.is_empty() || hidden.len() < contents.items.len();
        let open = press(cx, |this, window, cx| this.open_folder(window, cx));
        self.question(screen(title, text), None, cx)
            .when(!contents.items.is_empty(), |screen| {
                screen.child(self.items(contents, hidden, cx))
            })
            .when(has_options, |screen| {
                screen.child(
                    div()
                        .w(rems_from_px(WIDTH))
                        .max_w_full()
                        .mt(rems_from_px(14.))
                        .flex()
                        .flex_col()
                        .gap(rems_from_px(12.))
                        .children(obsidian)
                        .children(sync),
                )
            })
            .child(main_button("start.go", tr!("Continue"), is_ready, open))
    }

    fn items(&self, contents: &Contents, hidden: &FxHashSet<String>, cx: &Context<Self>) -> Div {
        let chosen = contents.items.len() - hidden.len();
        let shown = contents
            .items
            .iter()
            .filter(|item| !hidden.contains(&item.name));
        let notes = shown.map(|item| item.notes).sum();
        let notes = notes_of(notes);
        let count = contents.items.len();
        let items = tr!(
            count,
            one: "{chosen} of {count} item",
            other: "{chosen} of {count} items"
        );
        let count = match contents.is_partial {
            true => tr!("{items}, at least {notes}"),
            false => format!("{items}, {notes}"),
        };
        let state = match (hidden.is_empty(), chosen) {
            (true, _) => Toggled::True,
            (false, 0) => Toggled::False,
            (false, _) => Toggled::Mixed,
        };
        let set_all = |this: &mut Self, is_shown, cx: &mut Context<Self>| {
            this.set_all_shown(is_shown, cx);
        };
        let head = line_to_choose(
            "start.all".into(),
            tr!("Select All").into(),
            state,
            set_all,
            cx,
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Label::new(tr!("Select All")).weight(FontWeight::MEDIUM)),
        )
        .child(
            Label::new(count)
                .size(LabelSize::Small)
                .tone(Tone::Secondary),
        );
        let head = named("start.all").p(LIST_PADDING).child(head);
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let Stage::Folder {
                contents: Some(contents),
                hidden,
                ..
            } = &this.stage
            else {
                return Vec::new();
            };
            let items = contents.items.iter().skip(range.start).take(range.len());
            items
                .map(|item| this.item(item, !hidden.contains(&item.name), cx))
                .collect()
        });
        let rows_shown = (contents.items.len() as f32).min(MOST_ROWS);
        let height = ListRow::height(false, cx) * rows_shown + LIST_PADDING * 2.;
        let list = uniform_list("start.items", contents.items.len(), rows)
            .h(height)
            .p(LIST_PADDING);
        frame(cx).child(head).child(line(cx)).child(list)
    }

    fn item(&self, item: &Item, is_shown: bool, cx: &Context<Self>) -> Div {
        let id = SharedString::from(format!("start.item.{}", item.name));
        let detail = match (item.is_folder, item.notes) {
            (true, 0) => tr!("No notes").to_string(),
            (true, notes) => notes_of(notes),
            (false, 0) => tr!("File").to_string(),
            (false, _) => tr!("Note").to_string(),
        };
        let icon = match (item.is_folder, item.notes) {
            (true, _) => IconName::Folder,
            (false, 0) => IconName::File,
            (false, _) => IconName::FileText,
        };
        let name = item.name.clone();
        let set = move |this: &mut Self, is_shown, cx: &mut Context<Self>| {
            this.set_shown(&name, is_shown, cx);
        };
        let row = line_to_choose(
            id.clone(),
            item.name.clone().into(),
            is_shown.into(),
            set,
            cx,
        )
        .child(Icon::new(icon).color(cx.theme().colors.text_secondary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Label::new(item.name.clone())),
        )
        .child(
            Label::new(detail)
                .size(LabelSize::Small)
                .tone(Tone::Secondary),
        );
        named(id).child(row)
    }

    fn scheme(&self, cx: &Context<Self>) -> Screen {
        let [light, dark] = self.papers;
        let choice = |id: &'static str, scheme, label, paper: Div| {
            let is_chosen = self.scheme == scheme;
            let choose = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.choose_scheme(scheme, window, cx);
            };
            let colors = &cx.theme().colors;
            let ring = match is_chosen {
                true => colors.accent,
                false => colors.border,
            };
            let picture = div()
                .h(rems_from_px(92.))
                .p(px(2.))
                .rounded(rems_from_px(12.))
                .border_2()
                .border_color(ring)
                .child(paper);
            let select = press(cx, choose);
            div()
                .id(id)
                .debug_selector(|| id.to_owned())
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(rems_from_px(10.))
                .on_click(cx.listener(move |this, _, window, cx| choose(this, window, cx)))
                .child(picture.w_full())
                .child(
                    RadioButton::new(id, label, is_chosen)
                        .on_select(move |window, cx| select(window, cx)),
                )
        };
        let open = press(cx, |this, window, cx| this.open_first(window, cx));
        self.question(
            screen(
                tr!("Light or dark?"),
                tr!("You can change it later, in the Appearance settings."),
            ),
            None,
            cx,
        )
        .track_focus(&self.focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" && this.focus.is_focused(window) {
                this.open_first(window, cx);
            }
        }))
        .child(
            div()
                .w(rems_from_px(WIDTH))
                .max_w_full()
                .mt(rems_from_px(18.))
                .flex()
                .gap(rems_from_px(12.))
                .child(choice(
                    "start.light",
                    ColorScheme::Light,
                    tr!("Light"),
                    light.draw(),
                ))
                .child(choice(
                    "start.dark",
                    ColorScheme::Dark,
                    tr!("Dark"),
                    dark.draw(),
                ))
                .child(choice(
                    "start.system",
                    ColorScheme::System,
                    tr!("System"),
                    light.draw_beside(dark),
                )),
        )
        .child(main_button("start.go", tr!("Open Vault"), true, open))
    }

    fn sync_choice(&self, cx: &Context<Self>) -> Option<Div> {
        let this = cx.weak_entity();
        let toggle = move |is_on: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.wants_sync = is_on;
                cx.notify();
            })
            .ok();
        };
        let label = match self.account.is_some() {
            true => tr!("Sync with my account"),
            false => tr!("Set up sync next"),
        };
        Self::has_sync(cx).then(|| {
            option(
                "start.sync",
                label,
                tr!(
                    "Otherwise the notes are only on this computer. You can turn on sync at any \
                     time."
                ),
                self.wants_sync,
                toggle,
                cx,
            )
        })
    }

    fn question(&self, words: [Div; 2], picture: Option<Div>, cx: &App) -> Screen {
        question(words, picture, self.problem.clone(), cx)
    }
}

/// A row with a checkbox, all of which chooses.
fn line_to_choose(
    id: SharedString,
    label: SharedString,
    state: Toggled,
    choose: impl Fn(&mut Page, bool, &mut Context<Page>) + 'static,
    cx: &Context<Page>,
) -> Stateful<Div> {
    let this = cx.weak_entity();
    let choose = Rc::new(move |is_chosen, cx: &mut App| {
        this.update(cx, |this, cx| choose(this, is_chosen, cx)).ok();
    });
    let toggle = Rc::clone(&choose);
    let checkbox = Checkbox::new(id.clone(), label, state)
        .hide_label()
        .on_toggle(move |is_on, _, cx| toggle(is_on, cx));
    let theme = cx.theme();
    let hover = theme.colors.fill_quiet;
    div()
        .id(SharedString::from(format!("{id}.row")))
        .flex()
        .items_center()
        .gap(rems_from_px(10.))
        .px(rems_from_px(8.))
        .h(ListRow::height(false, cx))
        .rounded(theme.metrics.row_radius)
        .hover(move |row| row.bg(hover))
        .on_click(move |_, _, cx| choose(state != Toggled::True, cx))
        .child(checkbox)
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = match &self.stage {
            Stage::Start => self.start(cx),
            Stage::Local => self.local(cx),
            Stage::Create => self.new_vault(cx),
            Stage::Account => {
                let account = self.account.as_ref();
                let view = account.map(|account| account.view.clone());
                return self.around(div().children(view), cx);
            }
            Stage::Folder {
                folder,
                contents,
                hidden,
                uses_obsidian_settings,
            } => self.existing_folder(
                folder,
                contents.as_ref(),
                hidden,
                *uses_obsidian_settings,
                cx,
            ),
            Stage::Scheme { .. } => self.scheme(cx),
        };
        self.around(screen.arrive(self.step), cx)
    }
}

impl Page {
    /// What is always there around a screen.
    fn around(&self, screen: impl IntoElement, cx: &Context<Self>) -> Div {
        let has_back = match &self.stage {
            Stage::Start => false,
            Stage::Account => self
                .account
                .as_ref()
                .is_none_or(|account| (account.can_go_back)(cx)),
            _ => true,
        };
        let back = named("start.back").child(
            Button::new("start.back", tr!("Back"))
                .icon(IconName::ChevronLeft)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
        );
        let version = Label::new(concat!("Pitaya ", env!("CARGO_PKG_VERSION")));
        let foot = div()
            .flex_none()
            .w_full()
            .h(rems_from_px(44.))
            .px(rems_from_px(16.))
            .flex()
            .items_center();
        let foot = match has_back {
            true => foot.child(back),
            false => foot
                .justify_center()
                .child(version.size(LabelSize::Small).tone(Tone::Muted)),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("start")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(rems_from_px(32.))
                    .pt(rems_from_px(44.))
                    .child(div().my_auto().max_w_full().child(screen)),
            )
            .child(foot)
    }
}
