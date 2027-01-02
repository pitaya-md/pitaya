//! Who shares a vault, what everyone may open, and which notes are on the web. It shows what the server says and asks it for
//! changes. The server decides, and the engine of sync shares the key of the vault.

mod access_view;
mod authors;
mod change;
mod group_dialog;
mod guest_places;
mod held_links;
mod invite_dialog;
mod members_page;
mod person_dialog;
mod public_links;
mod public_templates_view;
mod publish_view;
mod share_template_view;
mod shared_note;
mod shared_note_view;
mod shared_page;
mod team_people;
mod team_templates;
mod template_review;

use std::{cell::Cell, rc::Rc};

use database_ui::SHARE_DATABASE;
use gpui::{App, Context, Entity, SharedString, Task, Window};
use language::{Text, tr};
use settings_ui::open_settings;
use sync::{
    Role, UserId,
    wire::{Member, VaultOverview},
};
use sync_ui::{VaultSync, dialog, member_name};
use templates_ui::{SHARE_TEMPLATE, TemplatesEvent, VaultTemplates};
use ui::{IconName, MenuItem, Toast, ToastKind};
use vault::VaultPath;
use workspace::{
    Command, Commands, FileMenuExtension, FileMenuExtensions, IdTaken, OpenVault, OpenVaultEvent,
    Workspace,
};

language::translations!();

pub use access_view::AccessView;
pub use change::NotChanged;
pub use group_dialog::GroupDialog;
pub use held_links::Hold;
pub use invite_dialog::InviteDialog;
pub use members_page::MembersPage;
pub use person_dialog::PersonDialog;
use public_links::{PageBehind, PageHeld, PagesHeld};
pub use public_links::{PageEnded, PublicLinks};
pub use publish_view::PublishView;
pub use share_template_view::{ShareTemplateView, Subject};
pub use shared_note_view::SharedNoteView;
pub use team_templates::{Draft, NotShared, Reach, TeamTemplates};

/// The roles that a member can get.
const ROLES: [Role; 3] = [Role::Admin, Role::Editor, Role::Viewer];
/// How many templates or notes a question names.
const MOST_NAMES: usize = 5;
const MANAGE_ACCESS: &str = "sharing.access";
const PUBLISH: &str = "sharing.publish";

/// Call it after `sync_ui::init`, `templates_ui::init` and `database_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    members_page::register(cx);
    authors::init(cx);
    let commands = [
        Command::in_workspace(MANAGE_ACCESS, tr!("Manage Access…"), AccessView::open)
            .icon(IconName::User)
            .more_menu(1)
            .also_called(&["share", "invite", "permissions"]),
        Command::in_workspace(PUBLISH, tr!("Publish to Web…"), PublishView::open)
            .icon(IconName::Link)
            .more_menu(0)
            .also_called(&["share", "public link"]),
        Command::in_workspace(
            "sharing.open-public-note",
            tr!("Open Public Note…"),
            |workspace, window, cx| SharedNoteView::open(None, workspace, window, cx),
        ),
        Command::in_workspace(
            "sharing.members",
            tr!("Open People Settings"),
            |_, _, cx| {
                open_settings(Some(members_page::PAGE), cx);
            },
        )
        .also_called(&["share", "invite", "members"]),
    ];
    Commands::register(tr!("Sharing"), commands, cx)?;
    let share = Command::in_workspace(
        SHARE_TEMPLATE,
        tr!("Share Template…"),
        ShareTemplateView::open,
    )
    .icon(IconName::User);
    Commands::register(tr!("Templates"), [share], cx)?;
    let share = Command::in_workspace(
        SHARE_DATABASE,
        tr!("Share Database as Template…"),
        ShareTemplateView::open_database,
    )
    .icon(IconName::User);
    Commands::register(tr!("Databases"), [share], cx)?;
    shared_note_view::register(cx)?;
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let open = workspace.vault().clone();
        let links = PublicLinks::of(&open, cx);
        cx.subscribe(&links, |workspace, links, event: &PageBehind, cx| {
            let PageBehind { link, note } = event;
            let name = note.split_extension().0;
            let toast = Toast::new(
                ToastKind::Error,
                tr!("The public page of “{name}” is older than the note"),
            )
            .description(tr!(
                "It waits until you check that this is still the note to publish."
            ))
            .action(tr!("Review…"), open_page(note, cx));
            show_while_waiting(toast, vec![link.clone()], workspace, &links, cx);
        })
        .detach();
        cx.subscribe(&links, |workspace, links, PagesHeld(notes), cx| {
            let toast = match notes.as_slice() {
                [PageHeld { note, hold, .. }] => {
                    let name = note.split_extension().0;
                    let title = tr!("Should “{name}” stay on the web?");
                    Toast::new(ToastKind::Error, title)
                        .description(format!("{}.", hold.reason()))
                        .action(tr!("Review…"), open_page(note, cx))
                }
                notes => {
                    let title = tr!("Should {count} notes stay on the web?", count = notes.len());
                    Toast::new(ToastKind::Error, title)
                        .description(tr!("Their pages do not follow them until you decide."))
                        .action(tr!("Review…"), |_, cx| {
                            open_settings(Some(members_page::PAGE), cx);
                        })
                }
            };
            let waiting = notes.iter().map(|held| held.link.clone()).collect();
            show_while_waiting(toast, waiting, workspace, &links, cx);
        })
        .detach();
        cx.subscribe(&links, |workspace, _, NotChanged(problem), cx| {
            let toast = Toast::new(ToastKind::Error, tr!("The sharing did not change"))
                .description(problem.clone());
            workspace.show_toast(toast, cx);
        })
        .detach();
        cx.subscribe(&links, |workspace, _, ended: &PageEnded, cx| {
            let (PageEnded::Moved(note) | PageEnded::Away(note)) = ended;
            let name = note.split_extension().0;
            let title = tr!("“{name}” is no longer on the web");
            let toast = Toast::new(ToastKind::Error, title);
            let toast = match ended {
                PageEnded::Moved(note) => toast
                    .description(tr!(
                        "Its public page ended when the note left a folder with limited access. \
                         Publish it again to get another link."
                    ))
                    .action(tr!("Publish…"), open_page(note, cx)),
                PageEnded::Away(_) => toast.description(tr!(
                    "Its public page ended when the note was moved or deleted. If you still have \
                     the note, publish it again to get another link."
                )),
            };
            workspace.show_toast(toast, cx);
        })
        .detach();
        let templates = TeamTemplates::of(&open, cx);
        if let Some(window) = window {
            let store = VaultTemplates::of(&open, cx);
            cx.subscribe_in(&store, window, |workspace, _, event, window, cx| {
                if let TemplatesEvent::Managed(id) = event {
                    ShareTemplateView::open_shared(id, workspace, window, cx);
                }
            })
            .detach();
            cx.observe_window_activation(window, |workspace, window, cx| {
                if window.is_window_active() {
                    let templates = TeamTemplates::of(workspace.vault(), cx);
                    templates.update(cx, TeamTemplates::refresh);
                    let links = PublicLinks::of(workspace.vault(), cx);
                    links.update(cx, PublicLinks::look_again);
                }
            })
            .detach();
        }
        cx.subscribe(&templates, |workspace, _, event: &NotShared, cx| {
            let title = tr!(
                "Your team does not get the changes of “{name}”",
                name = event.name
            );
            let toast = Toast::new(ToastKind::Warning, title).description(event.problem.clone());
            workspace.show_toast(toast, cx);
        })
        .detach();
        cx.subscribe(&open, |workspace, open, event, cx| {
            if let OpenVaultEvent::Moved { from, to } = event
                && let Some(folder) = left_behind(&open, from, to, cx)
            {
                let toast = Toast::new(ToastKind::Warning, tr!("The access rule did not move"))
                    .description(tr!(
                        "“{folder}” had no notes yet, so the server does not know its new name. \
                         Choose Manage Access… in its menu to set it again."
                    ));
                workspace.show_toast(toast, cx);
            }
        })
        .detach();
    })
    .detach();
    let menu = FileMenuExtension::new("sharing", |_, vault, cx| {
        let sync = VaultSync::of(vault, cx).read(cx);
        sync.overview()
            .filter(|overview| overview.role.is_manager())?;
        let action = Commands::get(MANAGE_ACCESS, cx)?.action().boxed_clone();
        Some(Task::ready(Some(Box::new(move |menu: ui::Menu| {
            let item = MenuItem::action(tr!("Manage Access…"), action).icon(IconName::User);
            menu.item(item)
        }) as ui::AddItems)))
    });
    FileMenuExtensions::add(menu, cx)?;
    let menu = FileMenuExtension::new("publish", |path, vault, cx| {
        let sync = VaultSync::of(vault, cx);
        if !publish_view::can_publish(sync.read(cx), path) {
            return None;
        }
        let action = Commands::get(PUBLISH, cx)?.action().boxed_clone();
        Some(Task::ready(Some(Box::new(move |menu: ui::Menu| {
            menu.item(MenuItem::action(tr!("Publish to Web…"), action).icon(IconName::Link))
        }) as ui::AddItems)))
    });
    FileMenuExtensions::add(menu, cx)
}

/// Shows a toast about pages that wait for a person, until none of them waits anymore.
fn show_while_waiting(
    toast: Toast,
    waiting: Vec<String>,
    workspace: &Workspace,
    links: &Entity<PublicLinks>,
    cx: &mut Context<Workspace>,
) {
    let toast = workspace.replace_toast(None, toast, cx);
    let observation = Rc::new(Cell::new(None));
    let observed = observation.clone();
    observation.set(Some(cx.observe(links, move |workspace, links, cx| {
        let links = links.read(cx);
        if !waiting.iter().any(|link| links.waits(link)) {
            observed.take();
            workspace.dismiss_toast(toast, cx);
        }
    })));
}

/// Shows what is on the web of a note.
fn open_page(
    note: &VaultPath,
    cx: &Context<Workspace>,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let (workspace, note) = (cx.weak_entity(), note.clone());
    move |window, cx| {
        workspace
            .update(cx, |workspace, cx| {
                PublishView::open_note(workspace, note.clone(), window, cx);
            })
            .ok();
    }
}

/// The restricted folder of a rename whose rule stays at the old name. The server moves a rule only
/// with the files in it.
fn left_behind(
    open: &Entity<OpenVault>,
    from: &VaultPath,
    to: &VaultPath,
    cx: &mut App,
) -> Option<String> {
    let snapshot = open.read(cx).files().clone();
    let sync = VaultSync::of(open, cx).read(cx);
    let rules = &sync.overview()?.rules.items;
    let old = format!("{from}/");
    rules.iter().find_map(|rule| {
        let rest = rule.path.strip_prefix(&old)?;
        let folder = format!("{to}/{rest}");
        let folder = folder.strip_suffix('/')?;
        let entry = snapshot.entry(&VaultPath::parse(folder).ok()?)?;
        let is_empty = entry.descendants().all(vault::Entry::is_folder);
        is_empty.then(|| folder.to_owned())
    })
}

fn names_of<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(MOST_NAMES);
    let mut names: Vec<_> = names
        .take(MOST_NAMES)
        .map(|name| format!("“{name}”"))
        .collect();
    if more > 0 {
        names.push(tr!("{more} more"));
    }
    names.join(", ")
}

fn note_name(path: &str) -> &str {
    path.strip_suffix(".md").unwrap_or(path)
}

fn name_of(member: &Member) -> SharedString {
    member_name(member).to_owned().into()
}

fn name_of_id(overview: &VaultOverview, id: &UserId) -> SharedString {
    let mut members = overview.members.items.iter();
    members
        .find(|member| member.user_id == *id)
        .map_or_else(|| tr!("Unknown member").into(), name_of)
}

fn role_name(role: Role) -> Text {
    match role {
        Role::Owner => tr!("Owner"),
        Role::Admin => tr!("Admin"),
        Role::Editor => tr!("Editor"),
        Role::Viewer => tr!("Viewer"),
        Role::Guest => tr!("Guest"),
        Role::Unknown => tr!("Member"),
    }
}
