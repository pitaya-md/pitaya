use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use futures::FutureExt;
use gpui::{App, AppContext, ClipboardItem, Context, Global, Task, Window};
use language::tr;
use ui::{Alert, AlertButton, ButtonRole, ModalKind, Toast, ToastKind, show_alert};
use vault::{FileName, RecoveredId, RecoveredItem, TrashId, Vault, VaultPath};

use super::Workspace;
use crate::{
    actions::{Duplicate, MoveToTrash, NewFolder, NewNote, Rename, ShowRecoveredTexts},
    file_tree::FileTree,
    item::Reveal,
    note_view::title,
    outside_view::OutsideView,
    pane::OpenIn,
    panel::PanelTarget,
    recovered_texts::{RecoveredText, RecoveredTexts},
};

type MoveFile = dyn Fn(
    &mut Workspace,
    VaultPath,
    VaultPath,
    &mut Window,
    &mut Context<Workspace>,
) -> Task<bool>;

/// How files get other paths. Without one, a file moves and nothing else changes.
#[derive(Clone)]
pub struct FileMover {
    /// Moves or renames a file or folder when the user asks for it, wherever that is. It tells the
    /// user what went wrong, and answers as [`Workspace::move_file`] does.
    pub move_file: Rc<MoveFile>,
    /// The old and new paths of what moved when the app ended in the middle of it the last time,
    /// one after the other. Blocks.
    pub interrupted: fn(&Vault) -> Vec<(VaultPath, VaultPath)>,
}

impl Global for FileMover {}

impl Workspace {
    /// The file that a command is about: what the panel with the focus says, and the one in the
    /// active tab, or that its item chose, otherwise.
    pub fn target(&self, window: &Window, cx: &App) -> Option<VaultPath> {
        let panel = self.focused_panel(window, cx);
        match panel.map_or(PanelTarget::ActiveItem, |panel| panel.target(cx)) {
            PanelTarget::ActiveItem => {
                let pane = self.pane().read(cx);
                let chosen = pane.active_item().and_then(|item| item.chosen_file(cx));
                chosen.or_else(|| pane.active_path().cloned())
            }
            PanelTarget::Selection(path) => path,
        }
    }

    /// Where that file is, also when it is in no vault.
    pub(super) fn target_on_disk(&self, window: &Window, cx: &App) -> Option<PathBuf> {
        if let Some(path) = self.target(window, cx) {
            return Some(self.vault.read(cx).vault().location_of(&path));
        }
        let panel = self.focused_panel(window, cx);
        if panel.is_some_and(|panel| panel.target(cx) != PanelTarget::ActiveItem) {
            return None;
        }
        let location = self.pane().read(cx).active(cx)?.location;
        location.outside.map(|outside| outside.to_path_buf())
    }

    /// Shows a text that is in no vault, in a tab that the next window does not have. `file` has no
    /// symbolic links.
    pub(crate) fn open_outside(
        &mut self,
        file: Arc<Path>,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let location = OutsideView::location(file);
        self.open_in(OpenIn::NewTab, location, reveal, window, cx);
    }

    /// Copies the open file into the vault and shows the copy. The file stays where it is.
    pub(super) fn add_to_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.pane().read(cx);
        let view = pane.active_item().and_then(|item| item.downcast());
        let Some(view) = view else { return };
        let (path, text) = OutsideView::as_note(&view, cx);
        let added = self.vault.update(cx, |vault, cx| {
            vault.create_file(path, text.into_bytes(), cx)
        });
        self.then(
            added,
            tr!("The file was not added to the vault"),
            window,
            cx,
            |this, path, window, cx| this.open_path(path, None, window, cx),
        );
    }

    /// The same, but the note of a folder that shows as one item, such as a database.
    pub fn target_file(&self, window: &Window, cx: &App) -> Option<VaultPath> {
        let target = self.target(window, cx)?;
        Some(self.vault.read(cx).folder_pages().file_of(&target).clone())
    }

    /// The same, but the folder when the target is the note of one that shows as one item.
    fn target_item(&self, window: &Window, cx: &App) -> Option<VaultPath> {
        let target = self.target(window, cx)?;
        let folder = self.vault.read(cx).folder_pages().folder_of(&target);
        Some(folder.unwrap_or(target))
    }

    /// The folder where something new goes.
    pub fn target_folder(&self, window: &Window, cx: &App) -> VaultPath {
        let Some(target) = self.target(window, cx) else {
            return VaultPath::root();
        };
        let files = self.vault.read(cx).files();
        if files.entry(&target).is_some_and(vault::Entry::is_folder) {
            return target;
        }
        target.parent().unwrap_or_else(VaultPath::root)
    }

    pub(super) fn new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = FileName::parse(tr!("Untitled.md").as_str()) else {
            return;
        };
        let path = self.target_folder(window, cx).join(&name);
        self.create_and_show(OpenIn::NewTab, path, Some(Reveal::Title), window, cx);
    }

    /// Makes a note, or one with a number behind its name when that is taken, and shows it.
    pub(crate) fn create_note(
        &mut self,
        place: OpenIn,
        path: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_and_show(place, path, None, window, cx);
    }

    fn create_and_show(
        &mut self,
        place: OpenIn,
        path: VaultPath,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = self
            .vault
            .update(cx, |vault, cx| vault.create_note(path, cx));
        self.then(
            created,
            tr!("The note was not created"),
            window,
            cx,
            move |this, path, window, cx| this.open_and_reveal(place, path, reveal, window, cx),
        );
    }

    pub(super) fn new_folder(
        &mut self,
        _: &NewFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(name) = FileName::parse(tr!("Untitled").as_str()) else {
            return;
        };
        let path = self.target_folder(window, cx).join(&name);
        let created = self
            .vault
            .update(cx, |vault, cx| vault.create_folder(path, cx));
        self.then(
            created,
            tr!("The folder was not created"),
            window,
            cx,
            |this, path, window, cx| {
                this.rename_in_tree(path, window, cx);
            },
        );
    }

    pub(super) fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.target_item(window, cx) else {
            return;
        };
        if self.vault.read(cx).row_of(&path) == path {
            self.rename_in_tree(path, window, cx);
        } else {
            self.open_and_reveal(OpenIn::NewTab, path, Some(Reveal::Title), window, cx);
        }
    }

    fn rename_in_tree(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_panel(FileTree::ID, cx);
        if let Some(file_tree) = self.panel::<FileTree>() {
            file_tree.update(cx, |file_tree, cx| file_tree.rename(path, window, cx));
        }
    }

    /// Gives a file another name. A note keeps its extension, which the user does not see. False
    /// when it kept its name, as [`move_file`](Self::move_file) says.
    pub(crate) fn rename_to(
        &mut self,
        path: &VaultPath,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let hidden = path.name().strip_prefix(title(path)).unwrap_or_default();
        match FileName::parse(&format!("{name}{hidden}")) {
            Ok(name) => {
                let folder = path.parent().unwrap_or_else(VaultPath::root);
                self.move_file(path.clone(), folder.join(&name), window, cx)
            }
            Err(error) => {
                self.report(tr!("The file was not renamed"), &error, cx);
                Task::ready(false)
            }
        }
    }

    /// Renames a file or folder, or moves it, through the [`FileMover`]. True when it moved, and
    /// false when it has that path already, the user cancelled, or it failed and the user saw why.
    /// A rename that began goes on when the task is dropped.
    pub fn move_file(
        &mut self,
        from: VaultPath,
        to: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        if from == to {
            return Task::ready(false);
        }
        let moved = match cx.try_global::<FileMover>().cloned() {
            Some(mover) => (mover.move_file)(self, from, to, window, cx),
            None => self.move_plainly(from, to, cx),
        };
        let moved = moved.shared();
        cx.background_spawn(moved.clone()).detach();
        cx.background_spawn(moved)
    }

    fn move_plainly(&self, from: VaultPath, to: VaultPath, cx: &mut Context<Self>) -> Task<bool> {
        let moved = self
            .vault
            .update(cx, |vault, cx| vault.rename(from, to, cx));
        cx.spawn(async move |this, cx| {
            let moved = moved.await;
            if let Err(error) = &moved {
                let report = |this: &mut Self, cx: &mut Context<Self>| {
                    this.report(tr!("The file was not moved"), error, cx);
                };
                this.update(cx, report).ok();
            }
            moved.is_ok()
        })
    }

    pub(super) fn duplicate(&mut self, _: &Duplicate, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.target(window, cx) else {
            return;
        };
        let copied = self.vault.read(cx).duplicate(path, cx);
        self.then(
            copied,
            tr!("The file was not copied"),
            window,
            cx,
            |_, _, _, _| {},
        );
    }

    pub(super) fn move_to_trash(
        &mut self,
        _: &MoveToTrash,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.target_item(window, cx) {
            self.trash_file(path, window, cx);
        }
    }

    /// Moves a file or folder to the trash, and offers to take it back.
    pub fn trash_file(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let name = title(&path).to_owned();
        let trashed = self.vault.update(cx, |vault, cx| vault.trash(path, cx));
        self.then(
            trashed,
            tr!("The file was not moved to the trash"),
            window,
            cx,
            move |this, id, _, cx| this.offer_undo(name, id, cx),
        );
    }

    fn offer_undo(&mut self, name: String, id: TrashId, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let toast = Toast::new(ToastKind::Success, tr!("“{name}” is in the trash")).action(
            tr!("Undo"),
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.restore(id.clone(), window, cx).detach();
                })
                .ok();
            },
        );
        self.show_toast(toast, cx);
    }

    /// Brings a deleted file or folder back, and shows it when it is a file. Says whether that
    /// worked.
    pub fn restore(
        &mut self,
        id: TrashId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let restored = self.vault.read(cx).run(move |vault| vault.restore(&id), cx);
        cx.spawn_in(window, async move |this, cx| {
            let restored = restored.await;
            let is_restored = restored.is_ok();
            this.update_in(cx, |this, window, cx| match restored {
                Ok(path) => {
                    let files = this.vault.read(cx).vault().snapshot();
                    if files.entry(&path).is_some_and(|entry| !entry.is_folder()) {
                        this.open_path(path, None, window, cx);
                    }
                }
                Err(error) => this.report(tr!("The file was not restored"), &error, cx),
            })
            .ok();
            is_restored
        })
    }

    pub(super) fn show_recovered(
        &mut self,
        _: &ShowRecoveredTexts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let texts = self.vault.read(cx).run(read_recovered, cx);
        self.then(
            texts,
            tr!("Recovered texts could not be read"),
            window,
            cx,
            |this, texts, window, cx| {
                let workspace = cx.weak_entity();
                let view = cx.new(|cx| RecoveredTexts::new(texts, workspace, cx));
                this.modals.update(cx, |modals, cx| {
                    modals.open(ModalKind::Dialog, tr!("Recovered texts"), view, window, cx);
                });
            },
        );
    }

    /// Makes a note of a recovered text and shows it. Says whether that worked.
    pub(crate) fn restore_recovered(
        &mut self,
        item: RecoveredItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let name = item.name.as_deref().unwrap_or(tr!("Recovered.md").as_str());
        let path = match VaultPath::parse(name) {
            Ok(path) => path,
            Err(error) => {
                self.report(tr!("The text was not restored"), &error, cx);
                return Task::ready(false);
            }
        };
        let restored = self
            .vault
            .read(cx)
            .run(move |vault| vault.restore_recovered(&item.id, &path), cx);
        cx.spawn_in(window, async move |this, cx| {
            let restored = restored.await;
            let is_restored = restored.is_ok();
            this.update_in(cx, |this, window, cx| match restored {
                Ok(saved) => this.open_path(saved.path, None, window, cx),
                Err(error) => this.report(tr!("The text was not restored"), &error, cx),
            })
            .ok();
            is_restored
        })
    }

    /// Puts a recovered text on the clipboard.
    pub(crate) fn copy_recovered(&self, id: RecoveredId, cx: &mut Context<Self>) {
        let read = move |vault: &Vault| vault.read_recovered(&id);
        let read = self.vault.read(cx).run(read, cx);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| match read {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    this.show_toast(Toast::new(ToastKind::Success, tr!("Text copied")), cx);
                }
                Err(error) => this.report(tr!("The text was not copied"), &error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Deletes a recovered text when the user agrees. Says whether it is gone.
    pub(crate) fn discard_recovered(
        &mut self,
        item: RecoveredItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let alert = Alert {
            title: tr!("Delete this text for good?").into(),
            message: tr!("It is in no note, and it does not go to the trash.").into(),
            buttons: vec![
                AlertButton {
                    label: tr!("Delete").into(),
                    role: ButtonRole::Destructive,
                },
                AlertButton {
                    label: tr!("Keep").into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&alert, window, cx);
        let vault = self.vault.read(cx).vault().clone();
        cx.spawn(async move |this, cx| {
            if answer.await != Some(0) {
                return false;
            }
            let deleted = cx
                .background_spawn(async move { vault.discard_recovered(&item.id) })
                .await;
            if let Err(error) = &deleted {
                this.update(cx, |this, cx| {
                    this.report(tr!("The text was not deleted"), error, cx);
                })
                .ok();
            }
            deleted.is_ok()
        })
    }

    pub(super) fn look_for_recovered(&self, window: &Window, cx: &mut Context<Self>) {
        let recovered = self.vault.read(cx).run(vault::Vault::recovered, cx);
        self.then(
            recovered,
            tr!("Recovered texts could not be read"),
            window,
            cx,
            |this, found, _, cx| {
                if found.is_empty() {
                    return;
                }
                let count = found.len();
                let text = tr!(
                    count,
                    one: "{count} text was kept that could not go into its note",
                    other: "{count} texts were kept that could not go into their notes"
                );
                let toast = Toast::new(ToastKind::Info, text).action(tr!("Show"), |window, cx| {
                    window.dispatch_action(Box::new(ShowRecoveredTexts), cx);
                });
                this.show_toast(toast, cx);
            },
        );
    }
}

fn read_recovered(vault: &Vault) -> Result<Vec<RecoveredText>, vault::Error> {
    let texts = vault.recovered()?.into_iter().map(|item| {
        let bytes = vault.read_recovered(&item.id)?;
        Ok(RecoveredText::new(item, &bytes))
    });
    texts.collect()
}
