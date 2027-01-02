use gpui::{App, Context, SharedString, WeakEntity, Window};
use language::{Text, tr};
use tags::COLORS;
use theme::parse_option_color;
use ui::{IconName, Menu, MenuItem, pick_color};
use workspace::{VaultSearch, Workspace};

use crate::{tag_dialog::RenameTagDialog, vault_tags::VaultTags};

/// Shows the search with the notes of a tag, where the user can add words.
pub fn search_in_tag(
    tag: &str,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.show_panel(VaultSearch::ID, window, cx);
    if let Some(search) = workspace.panel::<VaultSearch>() {
        search.update(cx, |search, cx| {
            search.set_query(&format!("tag:{tag} "), cx)
        });
    }
}

/// What the user can do with a tag.
pub(crate) fn tag_menu(
    menu: Menu,
    tag: &SharedString,
    workspace: &WeakEntity<Workspace>,
    cx: &mut App,
) -> Menu {
    let Some(open) = workspace.upgrade() else {
        return menu;
    };
    let vault = open.read(cx).vault().clone();
    let tags = VaultTags::of(&vault, cx);
    let current = tags.read(cx).color_code(tag).map(str::to_owned);
    let is_read_only = !tags.read(cx).may_change_colors();
    let item =
        |label: Text,
         run: fn(&SharedString, &mut Workspace, &mut Window, &mut Context<Workspace>)| {
            let (tag, workspace) = (tag.clone(), workspace.clone());
            MenuItem::new(label, move |window, cx| {
                workspace
                    .update(cx, |workspace, cx| run(&tag, workspace, window, cx))
                    .ok();
            })
        };
    let menu = menu
        .item(
            item(tr!("Search in Tag"), |tag, workspace, window, cx| {
                search_in_tag(tag, workspace, window, cx);
            })
            .icon(IconName::Search),
        )
        .item(
            item(tr!("Rename Tag…"), |tag, workspace, window, cx| {
                RenameTagDialog::open(tag.clone(), workspace, window, cx);
            })
            .icon(IconName::Pencil),
        )
        .separator()
        .heading(tr!("Color"));
    let is_custom = current
        .as_deref()
        .is_some_and(|current| COLORS.iter().all(|(_, code)| *code != current));
    let known = |name: Text, color: Option<&'static str>| {
        let (tag, workspace) = (tag.clone(), workspace.clone());
        let item = MenuItem::new(name, move |_, cx| {
            workspace
                .update(cx, |workspace, cx| set_color(&tag, color, workspace, cx))
                .ok();
        });
        item.checked(current.as_deref() == color)
            .disabled(is_read_only)
    };
    let no_color = known(tr!("No Color"), None);
    let menu = COLORS.iter().fold(menu, |menu, (name, code)| {
        menu.item(known(*name, Some(code)))
    });
    let start = current.as_deref().and_then(parse_option_color);
    let (tag, workspace) = (tag.clone(), workspace.clone());
    let choose = MenuItem::new(tr!("Custom Color…"), move |window, cx| {
        let (chosen, workspace) = (tag.clone(), workspace.clone());
        pick_color(
            tr!("Color of #{tag}"),
            start,
            move |color, cx| {
                let color = color.to_string();
                workspace
                    .update(cx, |workspace, cx| {
                        set_color(&chosen, Some(&color), workspace, cx);
                    })
                    .ok();
            },
            window,
            cx,
        );
    });
    menu.item(choose.checked(is_custom).disabled(is_read_only))
        .item(no_color)
}

fn set_color(tag: &str, color: Option<&str>, workspace: &Workspace, cx: &mut Context<Workspace>) {
    let tags = VaultTags::of(workspace.vault(), cx);
    let set = tags.update(cx, |tags, cx| tags.set_color(tag, color, cx));
    cx.spawn(async move |workspace, cx| {
        if let Err(error) = set.await {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.report(
                        tr!("The color of the tag was not kept").as_str(),
                        &error,
                        cx,
                    );
                })
                .ok();
        }
    })
    .detach();
}
