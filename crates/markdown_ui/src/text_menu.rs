//! The context menu of a note's text.

use crate::{actions::*, note_editor::NoteEditor};
use editor::actions::{Copy, CopyLine, Cut, DuplicateLine, Paste, PasteAsPlainText, SelectAll};
use gpui::{
    Action, App, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled, Task, Window, div,
};
use note_text::CalloutKind;
use std::rc::{Rc, Weak};
use theme::CalloutTypes;
use ui::{AddItems, ContextMenu, IconName, LateItems, Menu, MenuItem};

/// The longest text that the dictionary looks up.
const MAX_LOOK_UP: usize = 60;

type Entry = (&'static str, IconName, fn() -> Box<dyn Action>);

const FORMAT: &[Entry] = &[
    ("Bold", IconName::Bold, || Box::new(ToggleStrong)),
    ("Italic", IconName::Italic, || Box::new(ToggleEmphasis)),
    ("Strikethrough", IconName::Strikethrough, || {
        Box::new(ToggleStrikethrough)
    }),
    ("Highlight", IconName::Highlighter, || {
        Box::new(ToggleHighlight)
    }),
    ("Inline Code", IconName::Code, || Box::new(ToggleCode)),
    ("Link", IconName::Link, || Box::new(ToggleLink)),
];

const TURN_INTO: &[Entry] = &[
    ("Text", IconName::Text, || Box::new(TurnIntoText)),
    ("Heading 1", IconName::Heading, || Box::new(ToggleHeading1)),
    ("Heading 2", IconName::Heading, || Box::new(ToggleHeading2)),
    ("Heading 3", IconName::Heading, || Box::new(ToggleHeading3)),
    ("Quote", IconName::Blockquote, || Box::new(ToggleQuote)),
    ("Code Block", IconName::CodeBlock, || {
        Box::new(InsertCodeBlock)
    }),
    ("Task List", IconName::ListChecklist, || {
        Box::new(ToggleTask)
    }),
    ("Bulleted List", IconName::ListUnordered, || {
        Box::new(ToggleBulletedList)
    }),
    ("Numbered List", IconName::ListOrdered, || {
        Box::new(ToggleNumberedList)
    }),
];

const INSERT: &[Entry] = &[
    ("Link", IconName::Link, || Box::new(ToggleLink)),
    ("Image", IconName::Image, || Box::new(InsertImage)),
    ("Inline Formula", IconName::Function, || {
        Box::new(ToggleMath)
    }),
    ("Formula Block", IconName::Variable, || {
        Box::new(InsertMathBlock)
    }),
    ("Table", IconName::Grid, || Box::new(InsertTable)),
];

type TableEntry = (&'static str, fn() -> Box<dyn Action>);

const TABLE_ADD: &[TableEntry] = &[
    ("Row Above", || Box::new(AddTableRowAbove)),
    ("Row Below", || Box::new(AddTableRowBelow)),
    ("Row at End", || Box::new(AddTableRowAtEnd)),
    ("Column Left", || Box::new(AddTableColumnLeft)),
    ("Column Right", || Box::new(AddTableColumnRight)),
    ("Column at End", || Box::new(AddTableColumnAtEnd)),
];

const TABLE_DUPLICATE: &[TableEntry] = &[
    ("Row", || Box::new(DuplicateTableRow)),
    ("Column", || Box::new(DuplicateTableColumn)),
];

const TABLE_MOVE: &[TableEntry] = &[
    ("Row Up", || Box::new(MoveTableRowUp)),
    ("Row Down", || Box::new(MoveTableRowDown)),
    ("Column Left", || Box::new(MoveTableColumnLeft)),
    ("Column Right", || Box::new(MoveTableColumnRight)),
];

const TABLE_ALIGN: &[TableEntry] = &[
    ("Left", || Box::new(AlignTableColumnLeft)),
    ("Center", || Box::new(AlignTableColumnCenter)),
    ("Right", || Box::new(AlignTableColumnRight)),
];

const TABLE_COPY: &[TableEntry] = &[
    ("Row", || Box::new(CopyTableRow)),
    ("Column", || Box::new(CopyTableColumn)),
    ("Table", || Box::new(CopyTable)),
    ("Table as Markdown", || Box::new(CopyTableAsMarkdown)),
];

const TABLE_SUBMENUS: &[(&str, &[TableEntry])] = &[
    ("Add", TABLE_ADD),
    ("Duplicate", TABLE_DUPLICATE),
    ("Move", TABLE_MOVE),
    ("Align Column", TABLE_ALIGN),
    ("Copy", TABLE_COPY),
];

const TABLE_DELETE: &[TableEntry] = &[
    ("Clear Cell", || Box::new(ClearTableCell)),
    ("Delete Row", || Box::new(DeleteTableRow)),
    ("Delete Column", || Box::new(DeleteTableColumn)),
    ("Delete Table", || Box::new(DeleteTable)),
];

fn add_entries(menu: Menu, entries: &[Entry]) -> Menu {
    entries.iter().fold(menu, |menu, (label, icon, action)| {
        menu.item(MenuItem::action(*label, action()).icon(*icon))
    })
}

fn add_table_entries(menu: Menu, entries: &[TableEntry]) -> Menu {
    entries.iter().fold(menu, |menu, (label, action)| {
        menu.item(MenuItem::action(*label, action()))
    })
}

fn add_table(menu: Menu) -> Menu {
    let menu = TABLE_SUBMENUS.iter().fold(menu, |menu, (label, entries)| {
        menu.submenu(*label, None, |menu| add_table_entries(menu, entries))
    });
    add_table_entries(menu, TABLE_DELETE)
}

fn add_callouts(menu: Menu) -> Menu {
    CalloutKind::known().fold(menu, |menu, name| {
        let label = CalloutKind::new(name, &CalloutTypes::default()).label();
        menu.item(MenuItem::action(label, Box::new(InsertCalloutOf(name))))
    })
}

type Insert = Rc<dyn Fn(&mut Window, &mut App)>;

/// Something that another crate can put into the text, from the menu "Insert".
struct Insertion {
    label: SharedString,
    icon: IconName,
    insert: Insert,
}

/// Adds to the context menu of a note's text.
pub trait MenuSource {
    /// The items for the menu that opens next. It opens only after the task, which must end soon.
    fn items(&self, cx: &mut App) -> Option<Task<Option<AddItems>>>;
}

#[derive(Default)]
pub(crate) struct TextMenu {
    sources: Vec<Weak<dyn MenuSource>>,
    insertions: Vec<Insertion>,
    items: LateItems,
}

impl TextMenu {
    pub fn add_source(&mut self, source: &Rc<dyn MenuSource>) {
        self.sources.push(Rc::downgrade(source));
    }
}

/// The text to look up in the dictionary, when what is selected is a word or a short phrase.
fn phrase(selected: &str) -> Option<&str> {
    let phrase = selected.trim();
    let is_short = phrase.len() <= MAX_LOOK_UP && !phrase.contains('\n');
    (is_short && phrase.contains(char::is_alphanumeric)).then_some(phrase)
}

fn dictionary_address(phrase: &str) -> String {
    let mut address = "dict://".to_owned();
    for byte in phrase.bytes() {
        if byte.is_ascii_alphanumeric() {
            address.push(byte.into());
        } else {
            address.push_str(percent_encoding::percent_encode_byte(byte));
        }
    }
    address
}

impl NoteEditor {
    /// Asks a source for items each time the context menu of the text opens, after the items of
    /// the app. The source goes away when nobody else holds it.
    pub fn add_menu_items(&mut self, source: &Rc<dyn MenuSource>) {
        self.text_menu.add_source(source);
    }

    /// Adds an item to the menu "Insert" of the text.
    pub fn add_insertion(
        &mut self,
        label: impl Into<SharedString>,
        icon: IconName,
        insert: impl Fn(&mut Window, &mut App) + 'static,
    ) {
        self.text_menu.insertions.push(Insertion {
            label: label.into(),
            icon,
            insert: Rc::new(insert),
        });
    }

    fn add_insertions(&self, menu: Menu) -> Menu {
        let menu = add_entries(menu, INSERT);
        let added = self.text_menu.insertions.iter();
        let menu = added.fold(menu, |menu, insertion| {
            let insert = insertion.insert.clone();
            let item = MenuItem::new(insertion.label.clone(), move |window, cx| {
                insert(window, cx);
            });
            menu.item(item.icon(insertion.icon))
        });
        menu.submenu("Callout", Some(IconName::ChatQuote), add_callouts)
    }

    fn build_text_menu(&self, menu: Menu, cx: &App) -> Menu {
        let editor = self.editor().read(cx);
        let selection = editor.selections().primary().range();
        let is_empty = selection.is_empty();
        let accepts_typing = editor.accepts_typing();
        let snapshot = editor.buffer().read(cx).snapshot();
        let selected = snapshot.slice(selection);
        let mut menu = menu;
        if let Some(phrase) = phrase(&selected).filter(|_| cfg!(target_os = "macos")) {
            let address = dictionary_address(phrase);
            let label = format!("Look Up “{phrase}”");
            menu = menu
                .item(MenuItem::new(label, move |_, cx| cx.open_url(&address)))
                .separator();
        }
        if accepts_typing {
            menu = menu.item(MenuItem::action("Cut", Box::new(Cut)).disabled(is_empty));
        }
        menu = menu.item(MenuItem::action("Copy", Box::new(Copy)).disabled(is_empty));
        if accepts_typing {
            menu = menu
                .item(MenuItem::action("Paste", Box::new(Paste)))
                .item(MenuItem::action(
                    "Paste as Plain Text",
                    Box::new(PasteAsPlainText),
                ));
        }
        menu = menu.item(MenuItem::action("Select All", Box::new(SelectAll)));
        menu = menu
            .separator()
            .item(MenuItem::action("Copy Line", Box::new(CopyLine)));
        if accepts_typing {
            menu = menu.item(MenuItem::action("Duplicate Line", Box::new(DuplicateLine)));
        }
        if accepts_typing && self.preview().is_some() {
            let is_in_cell = editor.is_in_cell();
            menu = menu.separator();
            if !is_in_cell {
                menu = menu.submenu("Turn Into", Some(IconName::Text), |menu| {
                    add_entries(menu, TURN_INTO)
                });
            }
            menu = menu.submenu("Insert", Some(IconName::Plus), |menu| {
                self.add_insertions(menu)
            });
            if is_in_cell {
                menu = add_table(menu.separator().heading("Table"));
            }
            menu = add_entries(menu.separator().heading("Format"), FORMAT);
        }
        self.text_menu.items.add_to(menu)
    }

    fn ask_for_menu_items(&mut self, cx: &mut App) -> Option<Task<()>> {
        self.text_menu
            .sources
            .retain(|source| source.strong_count() > 0);
        let sources = self.text_menu.sources.iter().filter_map(Weak::upgrade);
        let asked = sources.filter_map(|source| source.items(cx)).collect();
        self.text_menu.items.wait_for(asked, cx)
    }

    /// The text of the note, with its menu.
    pub(crate) fn text_with_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (build, ask) = (cx.weak_entity(), cx.weak_entity());
        let text = div()
            .size_full()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(
                    |this, event: &gpui::MouseDownEvent, window: &mut Window, cx| {
                        this.editor().clone().update(cx, |editor, cx| {
                            editor.select_for_menu(event.position, window, cx);
                        });
                        this.dismiss_selection_bar(window, cx);
                    },
                ),
            )
            .child(self.editor().clone());
        ContextMenu::new("text-menu", move |menu, _, cx| match build.upgrade() {
            Some(this) => this.read(cx).build_text_menu(menu, cx),
            None => menu,
        })
        .prepare(move |_, cx| {
            let this = ask.upgrade()?;
            this.update(cx, |this, cx| this.ask_for_menu_items(cx))
        })
        .size_full()
        .child(text)
    }
}
