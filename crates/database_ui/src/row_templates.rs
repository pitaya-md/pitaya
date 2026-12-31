use gpui::{AppContext, Context, Task, WeakEntity, Window};
use markdown::Frontmatter;
use properties::PropertyMap;
use templates_ui::{NameDialog, Names};
use ui::{Button, ButtonVariant, IconName, Menu, MenuItem, ModalKind, Popover};
use vault::VaultPath;

use crate::{
    open_database::{NewRow, Ready},
    page::{DatabasePage, page_item},
};

impl DatabasePage {
    /// New rows from the templates of the database, next to the button for an empty one.
    pub(crate) fn templates_menu(&self, ready: &Ready, cx: &Context<Self>) -> Popover {
        let templates = ready.database.config().templates.iter();
        let templates: Vec<_> = templates
            .map(|template| (template.id.clone(), template.name.clone()))
            .collect();
        let page = cx.weak_entity();
        let button = Button::icon_only("templates", IconName::ChevronDown, "New from Template")
            .variant(ButtonVariant::Default)
            .joined_left();
        Popover::menu(button, move |menu, _, _| {
            let menu = menu.heading("New from Template");
            if templates.is_empty() {
                let hint = page_item(
                    "Save a note as a template to use it here",
                    &page,
                    |_, _, _| {},
                );
                return menu.item(hint.disabled(true));
            }
            let menu = templates.iter().fold(menu, |menu: Menu, (id, name)| {
                let id = id.clone();
                let add = page_item(name.clone(), &page, move |page, window, cx| {
                    let template = Some(id.clone());
                    let new = NewRow {
                        template,
                        ..NewRow::default()
                    };
                    page.add_row(new, window, cx);
                });
                menu.item(add.icon(IconName::FileText))
            });
            templates.iter().fold(menu.separator(), |menu, (id, name)| {
                let id = id.clone();
                let label = format!("Delete “{name}”");
                let delete = page_item(label, &page, move |page, _, cx| {
                    page.delete_template(id.clone(), cx);
                });
                menu.item(delete.icon(IconName::Trash).destructive())
            })
        })
    }

    fn delete_template(&self, id: String, cx: &mut Context<Self>) {
        let delete = self.rows.read(cx).change_settings(
            move |config| config.templates.retain(|template| template.id != id),
            cx,
        );
        self.report("The template was not deleted", delete, cx);
    }

    /// Asks for a name and keeps the text and the values of a row for new ones.
    pub fn save_as_template(&self, row: VaultPath, window: &Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let name = live_index::title(&row).to_owned();
        self.in_workspace(window, cx, move |workspace, window, cx| {
            let dialog = cx.new(|cx| {
                let dialog =
                    NameDialog::new("Save as Template", "Save Template", "Name", window, cx);
                let dialog = dialog.name(&name, cx).required();
                dialog.on_confirm(move |names: Names, _, cx| {
                    page.update(cx, |page, cx| page.add_template(&row, names.name, cx))
                        .ok();
                })
            });
            workspace.open_modal(ModalKind::Dialog, "Save as template", dialog, window, cx);
        });
    }

    fn add_template(&self, row: &VaultPath, name: String, cx: &mut Context<Self>) {
        let vault = self.rows.read(cx).vault().clone();
        let document = vault.update(cx, |vault, cx| vault.open_document(row, cx));
        let added: Task<anyhow::Result<()>> = cx.spawn(async move |this, cx| {
            let document = document.await?;
            let source = document.read_with(cx, |document, cx| {
                document.buffer().read(cx).snapshot().to_string()
            });
            let change = this.update(cx, |this, cx| {
                let (properties, body) = this.template_of(&source, cx)?;
                let change = this.rows.read(cx).change_settings(
                    move |config| {
                        config.add_template(&name, properties.clone(), &body);
                    },
                    cx,
                );
                Ok::<_, anyhow::Error>(change)
            })??;
            Ok(change.await?)
        });
        self.report("The template was not saved", added, cx);
    }

    /// The text and the values of a note, without those that the app writes itself.
    fn template_of(
        &self,
        source: &str,
        cx: &Context<Self>,
    ) -> anyhow::Result<(PropertyMap, String)> {
        let body = Frontmatter::read(source).map_or(0, |frontmatter| frontmatter.range().end);
        let ready = self.ready(cx);
        let is_own = |key: &str| ready.is_none_or(|ready| !ready.database.is_read_only(key));
        let properties = PropertyMap::read(source)?;
        let properties = properties.iter().filter(|(key, _)| is_own(key));
        let properties = properties
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect();
        Ok((properties, source[body..].to_owned()))
    }
}

pub(crate) fn template_item(row: &VaultPath, page: &WeakEntity<DatabasePage>) -> MenuItem {
    let row = row.clone();
    page_item("Save as Template…", page, move |page, window, cx| {
        page.save_as_template(row.clone(), window, cx);
    })
}
