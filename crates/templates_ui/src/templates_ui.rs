//! Notes from templates: a new note, text at the cursor, the note of today, and the page that
//! manages the templates.

mod actions;
mod custom_value_dialog;
mod daily_template;
mod name_dialog;
mod new_template_dialog;
mod note_look;
mod template_choice;
mod template_form;
mod templates_page;
mod templates_summary;
mod vault_templates;

use gpui::{App, AppContext};
use settings::{Entry, Field, Page};
use settings_ui::{PagePart, PartPlace, provide_control, provide_fields};
use ui::IconName;
use workspace::{Command, Commands, IdTaken, ItemKinds, MenuName, Workspace};

use daily_template::DailyTemplate;
use templates_summary::TemplatesSummary;

pub use actions::{insert_template, open_daily_note};
pub use name_dialog::{NameDialog, Names};
pub use note_look::NoteLook;
pub use template_choice::{Purpose, TemplateChoice};
pub use template_form::{TemplateForm, unknown_values_note};
pub use templates_page::{Showing, TemplateRow, TemplatesPage, open_templates};
pub use vault_templates::{TemplatesEvent, VaultTemplates};

/// The id of the command that shares the template of the page. Another crate adds it.
pub const SHARE_TEMPLATE: &str = "templates.share";

const NEW_TEMPLATE: &str = "templates.new";
const OPEN_TEMPLATES: &str = "templates.manage";

/// Adds the page and the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    let fields = [
        Field::DailyNotesFolder,
        Field::DailyNotesFormat,
        Field::TeamTemplates,
    ];
    provide_fields(fields, cx);
    let daily_template = |config: &_, window: &mut _, cx: &mut App| {
        cx.new(|cx| DailyTemplate::new(config, window, cx))
    };
    provide_control(Field::DailyNotesTemplate, daily_template, cx);
    let list = Entry {
        id: "templates.list".into(),
        section: "Templates".into(),
        label: "Templates".into(),
        description: "Starting points for new notes, which open in a tab of their own.".into(),
        keywords: ["new template", "snippets", "open templates"]
            .map(Into::into)
            .into(),
    };
    PagePart::new(Page::Templates, PartPlace::Start, |config, window, cx| {
        cx.new(|cx| TemplatesSummary::new(config, window, cx))
    })
    .entries(move |_| vec![list.clone()])
    .add(cx);
    ItemKinds::add(TemplatesPage::kind(), cx)?;
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let store = VaultTemplates::of(workspace.vault(), cx);
        cx.subscribe_in(&store, window, |workspace, _, event, window, cx| {
            if let TemplatesEvent::Shown(id) = event {
                window.activate_window();
                open_templates(Some(id), Showing::Look, workspace, window, cx);
            }
        })
        .detach();
    })
    .detach();
    let daily = Command::in_workspace("navigate.daily-note", "Open Daily Note", open_daily_note)
        .keys("cmd-d")
        .yielding_to_focus()
        .menu(MenuName::File, 0)
        .icon(IconName::Calendar);
    Commands::register("Navigate", [daily], cx)?;
    let commands = [
        Command::in_workspace(
            "templates.create-note",
            "New Note from Template…",
            |workspace, window, cx| {
                TemplateChoice::open(Purpose::NewNote, workspace, window, cx);
            },
        )
        .menu(MenuName::File, 0),
        Command::in_workspace(
            "templates.insert",
            "Insert Template…",
            |workspace, window, cx| {
                TemplateChoice::open(Purpose::Insert, workspace, window, cx);
            },
        )
        .menu(MenuName::Edit, 5),
        Command::in_workspace(OPEN_TEMPLATES, "Open Templates", |workspace, window, cx| {
            open_templates(None, Showing::Look, workspace, window, cx);
        })
        .menu(MenuName::View, 1),
        Command::in_workspace(NEW_TEMPLATE, "New Template…", actions::new_template),
        Command::in_workspace(
            "templates.save-note-as-template",
            "Save Note as Template…",
            actions::save_as_template,
        )
        .menu(MenuName::File, 4)
        .note_menu(1),
    ];
    Commands::register("Templates", commands, cx)
}
