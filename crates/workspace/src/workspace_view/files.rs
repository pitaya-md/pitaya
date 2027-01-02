use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use futures::FutureExt;
use gpui::{App, AppContext, ClipboardItem, Context, Focusable, Global, Task, TaskExt, Window};
use language::tr;
use ui::{Alert, AlertButton, ButtonRole, ModalKind, Toast, ToastKind, show_alert};
use vault::{FileName, RecoveredId, RecoveredItem, TrashId, Vault, VaultPath};

use super::Workspace;
use crate::{
    actions::{
        Duplicate, MoveToTrash, NewFolder, NewNote, OpenInNewTab, Rename, ShowRecoveredTexts,
    },
    file_tree::FileTree,
    item::Reveal,
    note_view::title,
    outside_view::OutsideView,
    pane::OpenIn,
    panel::PanelTarget,
    recovered_texts::{RecoveredText, RecoveredTexts},
};

type MoveFiles =
    dyn Fn(&mut Workspace, FileMoves, &mut Window, &mut Context<Workspace>) -> Task<bool>;

/// A file or folder that gets another path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMove {
    pub from: VaultPath,
    pub to: VaultPath,
}

impl FileMove {
    fn reversed(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
        }
    }
}

/// Files and folders that move together, one after the other. None of them holds another.
#[derive(Clone, Debug)]
pub struct FileMoves {
    pub steps: Vec<FileMove>,
    /// Whether they go back to where they were.
    pub is_undo: bool,
}

/// What the user can take back with one key.
#[derive(Clone, Debug)]
pub(super) enum FileChange {
    Moved(Vec<FileMove>),
    Trashed(Vec<TrashId>),
}

/// How files get other paths. Without one, a file moves and nothing else changes.
#[derive(Clone)]
pub struct FileMover {
    /// Moves or renames files and folders when the user asks for it, wherever that is. It tells the
    /// user what went wrong, and answers as [`Workspace::move_file`] does.
    pub move_files: Rc<MoveFiles>,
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

    /// What a command for several files is about: those that the user selected together in the
    /// files, or the [`target`](Self::target).
    pub(super) fn targets(&self, window: &Window, cx: &App) -> Vec<VaultPath> {
        let files = self.panel::<FileTree>();
        let files = files.filter(|files| files.focus_handle(cx).contains_focused(window, cx));
        match files {
            Some(files) => files.read(cx).selection(cx),
            None => self.target(window, cx).into_iter().collect(),
        }
    }

    /// The path, but of the folder when it is the note of one that shows as one item.
    fn item_of(&self, path: VaultPath, cx: &App) -> VaultPath {
        let folder = self.vault.read(cx).folder_pages().folder_of(&path);
        folder.unwrap_or(path)
    }

    /// The names of the files that a command is about, one in each line.
    pub(super) fn copy_paths(
        &self,
        name: impl Fn(&Vault, &VaultPath) -> String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let vault = self.vault.read(cx).vault();
        let paths = self.targets(window, cx);
        let paths: Vec<_> = paths.iter().map(|path| name(vault, path)).collect();
        let outside = || Some(self.target_on_disk(window, cx)?.display().to_string());
        let text = Some(paths.join("\n")).filter(|text| !text.is_empty());
        if let Some(text) = text.or_else(outside) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn open_in_new_tabs(
        &mut self,
        _: &OpenInNewTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in self.targets(window, cx) {
            let vault = self.vault.read(cx);
            let is_page = vault.folder_pages().get(&path).is_some();
            let is_folder = vault
                .files()
                .entry(&path)
                .is_some_and(vault::Entry::is_folder);
            if is_page || !is_folder {
                self.open_from_sidebar(path, true, window, cx);
            }
        }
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
        let Some(target) = self.target(window, cx) else {
            return;
        };
        let path = self.item_of(target, cx);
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
        self.move_files(vec![FileMove { from, to }], window, cx)
    }

    /// The same for files and folders that move together: all of them, or none.
    pub fn move_files(
        &mut self,
        steps: Vec<FileMove>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let moves = FileMoves {
            steps,
            is_undo: false,
        };
        self.run_moves(moves, window, cx)
    }

    fn run_moves(
        &mut self,
        mut moves: FileMoves,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        moves.steps.retain(|step| step.from != step.to);
        if moves.steps.is_empty() {
            return Task::ready(false);
        }
        let change = (!moves.is_undo).then(|| FileChange::Moved(moves.steps.clone()));
        let moved = match cx.try_global::<FileMover>().cloned() {
            Some(mover) => (mover.move_files)(self, moves, window, cx),
            None => self.move_plainly(moves.steps, cx),
        };
        let moved = cx.spawn(async move |this, cx| {
            let has_moved = moved.await;
            if has_moved && let Some(change) = change {
                this.update(cx, |this, _| this.last_change = Some(change))
                    .ok();
            }
            has_moved
        });
        let moved = moved.shared();
        cx.background_spawn(moved.clone()).detach();
        cx.background_spawn(moved)
    }

    fn move_plainly(&self, steps: Vec<FileMove>, cx: &mut Context<Self>) -> Task<bool> {
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            for FileMove { from, to } in steps {
                let moved = vault.update(cx, |vault, cx| vault.rename(from, to, cx));
                if let Err(error) = moved.await {
                    let report = |this: &mut Self, cx: &mut Context<Self>| {
                        this.report(tr!("The file was not moved"), &error, cx);
                    };
                    this.update(cx, report).ok();
                    return false;
                }
            }
            true
        })
    }

    /// Takes the last move, rename or deletion back. False when there is none, or when the files
    /// went elsewhere since.
    pub(crate) fn undo_file_change(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.last_change.take() {
            None => false,
            Some(FileChange::Trashed(ids)) => {
                self.restore_all(ids, window, cx);
                true
            }
            Some(FileChange::Moved(steps)) => {
                let files = self.vault.read(cx).files();
                let can_go_back = steps
                    .iter()
                    .all(|step| files.contains(&step.to) && !files.contains(&step.from));
                if can_go_back {
                    let steps = steps.into_iter().rev().map(FileMove::reversed).collect();
                    let moves = FileMoves {
                        steps,
                        is_undo: true,
                    };
                    self.run_moves(moves, window, cx).detach();
                }
                can_go_back
            }
        }
    }

    pub(super) fn duplicate(&mut self, _: &Duplicate, window: &mut Window, cx: &mut Context<Self>) {
        for path in self.targets(window, cx) {
            let copied = self.vault.read(cx).duplicate(path, cx);
            self.then(
                copied,
                tr!("The file was not copied"),
                window,
                cx,
                |_, _, _, _| {},
            );
        }
    }

    pub(super) fn move_to_trash(
        &mut self,
        _: &MoveToTrash,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets = self.targets(window, cx).into_iter();
        let items = targets.map(|path| self.item_of(path, cx)).collect();
        self.trash_files(items, window, cx);
    }

    /// Moves a file or folder to the trash, and offers to take it back.
    pub fn trash_file(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        self.trash_files(vec![path], window, cx);
    }

    /// The same for files and folders that go together. None of them holds another.
    fn trash_files(&mut self, paths: Vec<VaultPath>, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut names = Vec::new();
            let mut ids = Vec::new();
            for path in paths {
                let name = title(&path).to_owned();
                let trashed = vault.update(cx, |vault, cx| vault.trash(path, cx)).await;
                match trashed {
                    Ok(id) => {
                        names.push(name);
                        ids.push(id);
                    }
                    Err(error) => this.update(cx, |this, cx| {
                        this.report(tr!("The file was not moved to the trash"), &error, cx);
                    })?,
                }
            }
            this.update(cx, |this, cx| this.offer_undo(&names, ids, cx))
        })
        .detach_and_log_err(cx);
    }

    fn offer_undo(&mut self, names: &[String], ids: Vec<TrashId>, cx: &mut Context<Self>) {
        let text = match names {
            [] => return,
            [name] => tr!("“{name}” is in the trash"),
            names => tr!("{count} items are in the trash", count = names.len()),
        };
        self.last_change = Some(FileChange::Trashed(ids.clone()));
        let this = cx.weak_entity();
        let toast = Toast::new(ToastKind::Success, text).action(tr!("Undo"), move |window, cx| {
            let ids = ids.clone();
            this.update(cx, |this, cx| this.restore_all(ids, window, cx))
                .ok();
        });
        self.show_toast(toast, cx);
    }

    /// Brings back what was deleted together. One file shows, several do not.
    fn restore_all(&mut self, ids: Vec<TrashId>, window: &mut Window, cx: &mut Context<Self>) {
        if let [id] = &*ids {
            self.restore(id.clone(), window, cx).detach();
            return;
        }
        self.forget_trashed(&ids);
        let restore = move |vault: &Vault| {
            let failures = ids.iter().filter_map(|id| vault.restore(id).err());
            Ok(failures.collect::<Vec<_>>())
        };
        let failure = tr!("The file was not restored");
        let restored = self.vault.read(cx).run(restore, cx);
        self.then(restored, failure, window, cx, move |this, errors, _, cx| {
            for error in errors {
                this.report(failure, &error, cx);
            }
        });
    }

    /// What is back from the trash is not there for the next undo.
    fn forget_trashed(&mut self, back: &[TrashId]) {
        self.last_change.take_if(|change| match change {
            FileChange::Moved(_) => false,
            FileChange::Trashed(ids) => ids.iter().any(|id| back.contains(id)),
        });
    }

    /// Brings a deleted file or folder back, and shows it when it is a file. Says whether that
    /// worked.
    pub fn restore(
        &mut self,
        id: TrashId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        self.forget_trashed(std::slice::from_ref(&id));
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
                this.open_modal(ModalKind::Dialog, tr!("Recovered texts"), view, window, cx);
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
