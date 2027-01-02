use std::{rc::Rc, sync::Arc};

use editor::{
    Bias, Buffer, EditKind, Editor, EditorEvent, EditorStyle, Selection,
    actions::{InsertNewline, KeepPrimarySelection, MoveDown, MoveUp},
};
use emoji_picker::{EmojiPicker, EmojiPickerEvent};
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Edges, Entity, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Refineable, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, TextStyle, WeakEntity,
    Window, div, prelude::FluentBuilder, px,
};
use language::tr;
use markdown::patch_frontmatter;
use theme::Hook;
use ui::{
    Button, ButtonVariant, Icon, IconName, KeepTyped, Label, LabelSize, Popover, ThemeContext,
    Tone, rems_from_px,
};
use vault::VaultPath;

use crate::{
    app_state::AppStore,
    document::Document,
    look::{NoteStyle, note_font_size},
    note_icon::icon_change,
    note_view::title,
    open_vault::{ChangeWait, OpenVault},
    registry::{Registered, Registry},
    workspace_view::Workspace,
};

const SPACE_ABOVE: Pixels = px(40.);
const ROW_HEIGHT: Pixels = px(24.);
/// Next to text of size 1.
const TITLE_SCALE: f32 = 26. / 14.;
const TITLE_LINE_HEIGHT: f32 = 32. / 26.;
const REM: Pixels = px(16.);
const HEIGHT_AROUND_TITLE: Pixels = px(36.);
const HEADER_GROUP: &str = "note-header";
const ICON_SIZE: f32 = 42.;
const ICON_PADDING: f32 = 8.;
const SPACE_BELOW_ICON: f32 = 8.;
/// What the button that adds an icon takes to the left of the title.
const ADD_ICON_WIDTH: Pixels = px(34.);

/// A note in a tab, for what its header shows about it.
#[derive(Clone)]
pub struct HeadedNote {
    pub document: Entity<Document>,
    pub vault: Entity<OpenVault>,
    pub workspace: WeakEntity<Workspace>,
}

type Open = dyn Fn(HeadedNote, &mut Window, &mut App) -> AnyView;

/// A button at the top of every note, such as the one for its bookmark.
pub struct NoteHeaderItem {
    id: Arc<str>,
    open: Box<Open>,
}

/// Every button at the top of notes. A note has those that were there when it opened.
pub type NoteHeaderItems = Registry<NoteHeaderItem>;

impl Registered for NoteHeaderItem {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl NoteHeaderItem {
    pub fn new<V: Render>(
        id: impl Into<Arc<str>>,
        open: impl Fn(HeadedNote, &mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open: Box::new(move |note, window, cx| open(note, window, cx).into()),
        }
    }
}

/// The folder and the title of a note, above its text. Another title renames the note.
pub(crate) struct NoteHeader {
    note: HeadedNote,
    text: Entity<Editor>,
    title: Entity<Editor>,
    /// The title in the field when the note had it last.
    shown: String,
    renaming: Option<Task<()>>,
    /// Whether the title gets the next focus of the note, with all of it selected.
    waits_for_name: bool,
    items: Vec<AnyView>,
    icon: Option<SharedString>,
    picking: Option<(WeakEntity<EmojiPicker>, Subscription)>,
    _subscriptions: [Subscription; 3],
}

impl NoteHeader {
    /// The space that the text leaves for it.
    pub fn height(has_icon: bool, cx: &App) -> Pixels {
        let icon = match has_icon {
            true => px(ICON_SIZE + 2. * ICON_PADDING + SPACE_BELOW_ICON),
            false => Pixels::ZERO,
        };
        cx.theme().metrics.scaled(HEIGHT_AROUND_TITLE + icon) + title_height(cx)
    }

    pub fn icon(&self) -> Option<&SharedString> {
        self.icon.as_ref()
    }

    pub fn set_icon(&mut self, icon: Option<SharedString>, cx: &mut Context<Self>) {
        self.icon = icon;
        cx.notify();
    }

    /// Lets the user choose the icon of the note, which writes its property.
    pub fn icon_picker(
        &mut self,
        is_in_dialog: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EmojiPicker> {
        let picker = cx.new(|cx| {
            let recent = AppStore::state(cx).recent_emoji.iter();
            let recent = recent.map(SharedString::from).collect();
            let picker = EmojiPicker::new(recent, self.icon.is_some(), window, cx);
            match is_in_dialog {
                true => picker.padded(),
                false => picker,
            }
        });
        let chosen = cx.subscribe(&picker, |this, _, event, cx| match event {
            EmojiPickerEvent::Picked(emoji) => {
                AppStore::remember_emoji(emoji, cx);
                this.write_icon(Some(emoji.clone()), cx);
            }
            EmojiPickerEvent::Shuffled(emoji) => this.write_icon(Some(emoji.clone()), cx),
            EmojiPickerEvent::Removed => this.write_icon(None, cx),
        });
        self.picking = Some((picker.downgrade(), chosen));
        picker
    }

    fn write_icon(&self, icon: Option<SharedString>, cx: &mut Context<Self>) {
        if self.note.document.read(cx).is_read_only() {
            return;
        }
        let buffer = self.text.read(cx).buffer().clone();
        let source = buffer.read(cx).snapshot().to_string();
        let written = patch_frontmatter(&source, &[icon_change(icon)])
            .map_err(anyhow::Error::from)
            .and_then(|patch| {
                let edits = patch.replacements().iter();
                let edits = edits.map(|edit| (edit.range.clone(), edit.text.as_str()));
                Ok(buffer.update(cx, |buffer, cx| buffer.edit(edits, cx).map(drop))?)
            });
        if let Err(error) = written {
            self.note
                .workspace
                .update(cx, |workspace, cx| {
                    workspace.report(tr!("The icon was not changed"), &error, cx);
                })
                .ok();
        }
    }

    fn icon_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let is_read_only = self.note.document.read(cx).is_read_only();
        let button = match &self.icon {
            Some(icon) => {
                let face = div()
                    .w_full()
                    .py(rems_from_px(ICON_PADDING))
                    .flex()
                    .justify_center()
                    .child(Icon::emoji(icon.clone()).size(rems_from_px(ICON_SIZE)));
                if is_read_only {
                    return Some(face.into_any_element());
                }
                Button::content("note-icon", tr!("Change Icon"), face)
            }
            None if is_read_only => return None,
            None => Button::icon_only("note-icon", IconName::FaceSmile, tr!("Add Icon")),
        };
        let this = cx.entity();
        let open = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.icon_picker(false, window, cx))
        };
        let button = button.variant(ButtonVariant::Ghost);
        let popover = Popover::new(button, open);
        Some(popover.into_any_element())
    }

    pub fn new(
        note: HeadedNote,
        text: Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shown = title(note.document.read(cx).path()).to_owned();
        let buffer = cx.new(|_| Buffer::new(&shown));
        let style = title_style(text.read(cx).style(), cx);
        let title = cx.new(|cx| Editor::single_line(buffer, style, window, cx));
        let is_read_only = note.document.read(cx).is_read_only();
        title.update(cx, |title, _| title.set_read_only(is_read_only));
        let subscriptions = [
            cx.observe(&note.document, |this, document, cx| {
                let is_read_only = document.read(cx).is_read_only();
                let had_been = this.title.update(cx, |title, _| {
                    let had_been = title.is_read_only();
                    title.set_read_only(is_read_only);
                    had_been
                });
                if is_read_only && !had_been && this.renaming.is_none() {
                    this.show_title(cx);
                }
                this.follow_path(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &title,
                window,
                |this, title, event, window, cx| match event {
                    EditorEvent::Blurred => this.leave(window, cx),
                    // A field selects its text, and the next key would replace the whole title.
                    EditorEvent::Focused if this.waits_for_name => {
                        this.waits_for_name = false;
                        title.update(cx, Editor::select_all);
                    }
                    EditorEvent::Focused => title.update(cx, |title, cx| {
                        let end = title.snapshot().len();
                        if title.selections().primary().range() == (0..end) {
                            title.set_selections(Selection::caret(end), cx);
                        }
                    }),
                    _ => {}
                },
            ),
            // The title hears nothing when the window was not active while the focus moved.
            cx.subscribe_in(&text, window, |this, _, event, window, cx| {
                if matches!(event, EditorEvent::Focused) {
                    this.waits_for_name = false;
                    this.leave(window, cx);
                }
            }),
        ];
        go_up_to(&title, &text, cx);
        let items: Vec<Rc<NoteHeaderItem>> = NoteHeaderItems::all(cx).to_vec();
        let items = items
            .iter()
            .map(|item| (item.open)(note.clone(), window, cx));
        Self {
            items: items.collect(),
            icon: None,
            picking: None,
            note,
            text,
            title,
            shown,
            renaming: None,
            waits_for_name: false,
            _subscriptions: subscriptions,
        }
    }

    /// Has the title take the focus of the note once, so that the user can name it.
    pub fn wait_for_name(&mut self) {
        self.waits_for_name = true;
    }

    pub fn waits_for_name(&self) -> bool {
        self.waits_for_name
    }

    fn show_title(&mut self, cx: &mut Context<Self>) {
        self.shown = title_of(&self.note, cx);
        let shown = self.shown.clone();
        self.title.update(cx, |title, cx| {
            if title.snapshot().to_string() != shown {
                title.select_all(cx);
                title.insert(&shown, EditKind::Other, cx);
            }
        });
    }

    fn typed(&self, cx: &App) -> String {
        self.title.read(cx).snapshot().to_string()
    }

    /// Another path does not take away what the user is typing.
    fn follow_path(&mut self, cx: &mut Context<Self>) {
        let title = title_of(&self.note, cx);
        if title == self.shown {
            return;
        }
        if self.typed(cx) == self.shown {
            self.show_title(cx);
        } else {
            self.shown = title;
        }
    }

    /// Renames the note once the user left the field. It keeps the focus while another window is in
    /// front.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.title.focus_handle(cx).is_focused(window) {
            self.title.update(cx, |title, cx| {
                let end = title.snapshot().len();
                title.set_selections(Selection::caret(end), cx);
            });
            self.rename(window, cx);
        }
    }

    /// Gives the note the title that the user typed.
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        if self.renaming.is_some() || typed == self.shown {
            return;
        }
        let name = typed.trim();
        if name.is_empty() || name == self.shown {
            return self.show_title(cx);
        }
        let path = self.note.document.read(cx).path().clone();
        let renamed = self.note.workspace.update(cx, |workspace, cx| {
            workspace.rename_to(&path, name, window, cx)
        });
        let Ok(renamed) = renamed else { return };
        let change = self.note.vault.update(cx, |vault, _| {
            vault.begin_change(title(&path), ChangeWait::User)
        });
        self.renaming = Some(cx.spawn_in(window, async move |this, cx| {
            match renamed.await {
                true => drop(change),
                false => change.fail(),
            }
            this.update_in(cx, |this, window, cx| {
                this.renaming = None;
                if this.typed(cx) == typed {
                    this.show_title(cx);
                } else {
                    this.follow_path(cx);
                    this.leave(window, cx);
                }
            })
            .ok();
        }));
    }
}

impl Focusable for NoteHeader {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.title.focus_handle(cx)
    }
}

/// Moves the cursor from the first row of the text up into the title.
fn go_up_to(title: &Entity<Editor>, text: &Entity<Editor>, cx: &mut App) {
    let (title, weak) = (title.focus_handle(cx), text.downgrade());
    let go_up = move |_: &MoveUp, window: &mut Window, cx: &mut App| {
        let is_first = weak.read_with(cx, |text, _| {
            let selections = text.selections();
            let head = selections.primary().head;
            let top = |offset| Some(text.caret_bounds(offset, Bias::Left)?.top());
            let row = top(head);
            selections.len() == 1 && row.is_some() && row == top(0)
        });
        if !is_first.unwrap_or_default() {
            return cx.propagate();
        }
        window.focus(&title, cx);
        weak.update(cx, |text, cx| text.scroll_to(Pixels::ZERO, cx))
            .ok();
    };
    text.update(cx, |text, cx| text.on_action(go_up, cx));
}

fn title_of(note: &HeadedNote, cx: &App) -> String {
    title(note.document.read(cx).path()).to_owned()
}

fn title_size(cx: &App) -> Pixels {
    let hook = cx.theme().hook(Hook::NoteHeaderTitle);
    let size = hook.and_then(|hook| hook.rest.text.font_size);
    size.map_or_else(|| usual_title_size(cx), |size| size.to_pixels(REM))
}

fn usual_title_size(cx: &App) -> Pixels {
    (px(note_font_size(cx)) * TITLE_SCALE).round()
}

/// At least that of a title of the usual size, also for one that a theme makes smaller.
fn title_height(cx: &App) -> Pixels {
    let size = title_size(cx).max(usual_title_size(cx));
    (size * TITLE_LINE_HEIGHT).ceil()
}

fn title_style(text: &EditorStyle, cx: &App) -> EditorStyle {
    let size = title_size(cx);
    let weight = if cx.theme().source().is_builtin() {
        FontWeight::MEDIUM
    } else {
        FontWeight::BOLD
    };
    let mut title = TextStyle {
        font_weight: weight,
        ..text.text.clone()
    };
    if let Some(hook) = cx.theme().hook(Hook::NoteHeaderTitle) {
        title.refine(&hook.rest.text);
    }
    if let Some(font) = &cx.global::<NoteStyle>().heading_font {
        title.font_family = font.family.clone();
        title.font_fallbacks = Some(font.fallbacks.clone());
    }
    EditorStyle {
        text: TextStyle {
            font_size: size.into(),
            line_height: title_height(cx).into(),
            ..title
        },
        background: gpui::transparent_black().into(),
        padding: Edges::default(),
        max_text_width: None,
        line_numbers: None,
        ..text.clone()
    }
}

fn folders(path: &VaultPath) -> Option<String> {
    let folder = path.parent().filter(|folder| !folder.is_root())?;
    Some(folder.components().collect::<Vec<_>>().join(" › "))
}

impl Render for NoteHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.read(cx);
        let width = text
            .bounds()
            .map_or(Pixels::ZERO, |bounds| bounds.size.width);
        let (left, width) = text.text_column(width, window);
        let style = title_style(text.style(), cx);
        if *self.title.read(cx).style() != style {
            self.title
                .update(cx, |title, cx| title.set_style(style, cx));
        }
        let folders = folders(self.note.document.read(cx).path());
        let folders =
            folders.map(|folders| Label::new(folders).size(LabelSize::Small).tone(Tone::Muted));
        let title = cx
            .theme()
            .refine(div(), Hook::NoteHeaderTitle)
            .id("note-title")
            .debug_selector(|| "note-title".into())
            // The editor inside is the tab stop, with the same handle.
            .track_focus(&self.title.focus_handle(cx).tab_stop(false))
            .role(Role::TextInput)
            .aria_label(tr!("Note title"))
            .aria_value(self.title.read(cx).snapshot().to_string())
            .h(title_height(cx))
            .cursor_text()
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                cx.stop_propagation();
                window.focus(&this.text.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &KeepTyped, window, cx| this.rename(window, cx)))
            .on_action(cx.listener(|this, _: &InsertNewline, window, cx| {
                window.focus(&this.text.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                this.show_title(cx);
                window.focus(&this.text.focus_handle(cx), cx);
            }))
            .child(self.title.clone());
        let is_picking = self.picking.as_ref();
        let is_picking = is_picking.is_some_and(|(picker, _)| picker.upgrade().is_some());
        let button = self.icon_button(cx);
        let (icon, add_icon) = match &self.icon {
            Some(_) => (button, None),
            None => (None, button.filter(|_| left >= ADD_ICON_WIDTH)),
        };
        let icon = icon.map(|icon| {
            div()
                .w(rems_from_px(ICON_SIZE + 2. * ICON_PADDING))
                .ml(rems_from_px(-ICON_PADDING))
                .mb(rems_from_px(SPACE_BELOW_ICON))
                .child(icon)
        });
        let add_icon = add_icon.map(|add| {
            div()
                .absolute()
                .left(-ADD_ICON_WIDTH)
                .h_full()
                .flex()
                .items_center()
                .when(!is_picking, |add| {
                    add.opacity(0.)
                        .group_hover(HEADER_GROUP, |add| add.opacity(1.))
                        .hover(|add| add.opacity(1.))
                })
                .child(add)
        });
        div()
            .w_full()
            .pt(cx.theme().metrics.scaled(SPACE_ABOVE))
            .pl(left)
            .child(
                div()
                    .w(width)
                    .block_mouse_except_scroll()
                    .group(HEADER_GROUP)
                    .children(icon)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rems_from_px(8.))
                            .h(cx.theme().metrics.scaled(ROW_HEIGHT))
                            .child(div().flex_1().min_w_0().children(folders))
                            .children(self.items.iter().cloned()),
                    )
                    .child(div().relative().children(add_icon).child(title)),
            )
    }
}
