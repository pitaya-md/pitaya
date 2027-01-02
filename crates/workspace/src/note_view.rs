use std::{ops::Range, path::Path, sync::Arc};

use editor::{
    Bias, EditKind, Editor, EditorEvent, Selection,
    actions::{InsertTab, Paste},
};
use futures::FutureExt;
use gpui::{
    AnyElement, App, AppContext, Bounds, ClipboardEntry, Context, DragMoveEvent, Entity, EntityId,
    EventEmitter, ExternalPaths, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Pixels, Render, Resource, SharedString, Styled, Subscription,
    Task, WeakEntity, Window, canvas, div, fill, px, size,
};
use language::{Text, tr};
use markdown_ui::{LinkTarget, LivePreview, NoteEditor, NoteMode, OpenLink, actions::InsertImage};
use notes_index::find_picture;
use parking_lot::RwLock;
use properties::{PropertyMap, note_icon};
use serde_json::Value;
use settings::{EditorSettings, VaultSettings};
use settings_ui::{DeviceConfig, SettingsStore};
use theme::Hook;
use ui::{
    Button, ButtonVariant, ControlSize, Scrollbar, ThemeContext, Toast, ToastKind, Tone,
    rems_from_px, spoken, theme_picture,
};
use vault::{Vault, VaultPath};
use vim::Vim;

use crate::{
    actions::ShowRecoveredTexts,
    attachments::{self, Attachment, LinkStyle},
    document::{Document, DocumentEvent, Flushed, Problem},
    item::{Item, ItemEvent, ItemKind, OpenItem},
    look::{self, NoteStyle},
    note_extension::AttachedExtensions,
    note_header::{HeadedNote, NoteHeader},
    note_hover::{HoveredNote, NoteSpot},
    open_vault::OpenVault,
    outside,
    session::NotePosition,
    workspace_view::{Workspace, sentence},
};

const VIEW_ONLY: Text =
    tr!("You can only view this note. Someone who manages the vault can let you edit it.");
const READ_ONLY_FILE: Text =
    tr!("You can only read this file. Your account on this computer cannot change it.");
const DROP_MARK_WIDTH: Pixels = px(2.);

/// A note in a tab: an editor on the text of its document, its Live Preview, the bars over it, and
/// what is wrong with the file.
pub struct NoteView {
    document: Entity<Document>,
    editor: Entity<Editor>,
    /// Only for Markdown. Other text shows as it is.
    preview: Option<Entity<LivePreview>>,
    /// Shows the editor.
    writing: Entity<NoteEditor>,
    /// Only for Markdown.
    header: Option<Entity<NoteHeader>>,
    _extensions: Option<Entity<AttachedExtensions>>,
    /// Where the file is when it is in no vault.
    outside: Option<Arc<Path>>,
    /// Where the note is, for the threads that look for its pictures.
    path: Arc<RwLock<VaultPath>>,
    vault: WeakEntity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    settings: EditorSettings,
    /// Where folds start that wait for the preview of a large note.
    waiting_folds: Vec<usize>,
    has_problem: bool,
    /// The mode that others were told about last.
    last_mode: NoteMode,
    /// Where files go that are dragged over the text now.
    drop_place: Option<usize>,
    vim: Option<Entity<Vim>>,
    /// How much of the view's top the toolbar covers.
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ItemEvent> for NoteView {}

impl NoteView {
    /// The id of its [`ItemKind`].
    pub const KIND: &'static str = "note";

    pub(crate) fn new(
        document: Entity<Document>,
        position: NotePosition,
        open_vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let vault = open_vault.read(cx).vault().clone();
        let store = open_vault.read(cx).config().read(cx).settings.clone();
        let settings = store.read(cx).get().editor.clone();
        let note = document.read(cx);
        let (buffer, path) = (note.buffer().clone(), note.path().clone());
        let outside: Option<Arc<Path>> = note.outside().map(Into::into);
        let is_markdown = path.is_markdown() || outside.is_some() && is_outside_markdown(&path);
        let has_header = is_markdown && outside.is_none();
        let style = NoteStyle::get(&settings, header_height(has_header, false, cx), cx);
        let is_read_only = note.is_read_only();
        let editor = cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx));
        editor.update(cx, |editor, cx| {
            editor.set_read_only(is_read_only);
            editor.set_name(path.split_extension().0.to_owned(), cx);
        });
        let path = Arc::new(RwLock::new(path));
        if has_header {
            // Before the preview, which writes a picture without an address.
            choose_what_is_inserted(&editor, cx);
        }
        let preview = is_markdown.then(|| {
            let (editor, path, outside) = (editor.clone(), Arc::clone(&path), outside.clone());
            let find = move |destination: &str| match &outside {
                Some(file) => outside::find_image(file, destination),
                None => {
                    let note = path.read().clone();
                    find_image(&vault, &note, destination)
                }
            };
            cx.new(|cx| LivePreview::new(editor, style, find, cx))
        });
        let writing = {
            let (editor, preview) = (editor.clone(), preview.clone());
            cx.new(|cx| NoteEditor::new(editor, preview, window, cx))
        };
        let header = has_header.then(|| {
            let note = HeadedNote {
                document: document.clone(),
                vault: open_vault.clone(),
                workspace: workspace.clone(),
            };
            let header = cx.new(|cx| NoteHeader::new(note, editor.clone(), window, cx));
            let focus = header.focus_handle(cx);
            writing.update(cx, |writing, cx| {
                writing.set_header(header.clone(), focus, cx);
            });
            header
        });
        let extensions = preview.clone().map(|preview| {
            let (writing, document) = (writing.clone(), document.clone());
            let (vault, workspace) = (open_vault.clone(), workspace.clone());
            cx.new(|cx| {
                AttachedExtensions::new(writing, preview, document, vault, workspace, window, cx)
            })
        });
        if is_markdown {
            attach_what_is_pasted(&editor, cx);
        }
        // After the preview and the extensions, which know better what Tab means in some places.
        indent_with_spaces(&editor, &store, cx);
        let of_preview = preview.iter().flat_map(|preview| {
            [
                cx.subscribe_in(preview, window, Self::open_link),
                cx.observe(preview, |this, _, cx| {
                    this.restore_folds(cx);
                    this.follow_icon(cx);
                }),
            ]
        });
        let of_preview: Vec<_> = of_preview.collect();
        let has_problem = document.read(cx).problem().is_some();
        let subscriptions = [
            cx.observe(&writing, |this, writing, cx| {
                let mode = writing.read(cx).mode(cx);
                if std::mem::replace(&mut this.last_mode, mode) != mode {
                    cx.emit(ItemEvent::Changed);
                }
            }),
            cx.observe(&document, |this, document, cx| {
                let path = document.read(cx).path();
                if *this.path.read() != *path {
                    *this.path.write() = path.clone();
                }
                let name = path.split_extension().0.to_owned();
                let is_read_only = document.read(cx).is_read_only();
                this.editor.update(cx, |editor, cx| {
                    editor.set_name(name, cx);
                    if editor.is_read_only() != is_read_only {
                        editor.set_read_only(is_read_only);
                        cx.notify();
                    }
                });
                let has_problem = document.read(cx).problem().is_some();
                if std::mem::replace(&mut this.has_problem, has_problem) != has_problem {
                    cx.emit(ItemEvent::Changed);
                }
                cx.notify();
            }),
            cx.subscribe(&document, |this, _, event, cx| {
                this.workspace
                    .update(cx, |workspace, cx| show_copy(event, workspace, cx))
                    .ok();
            }),
            cx.subscribe(&editor, |_, _, event, cx| match event {
                EditorEvent::SelectionsChanged | EditorEvent::ViewportChanged(_) => {
                    cx.emit(ItemEvent::Moved);
                }
                EditorEvent::Focused | EditorEvent::Blurred => {}
            }),
            cx.observe_global::<NoteStyle>(Self::follow_style),
            cx.observe_in(&store, window, |this, store, window, cx| {
                let settings = &store.read(cx).get().editor;
                if this.settings != *settings {
                    let had_folding = this.settings.folding;
                    this.settings = settings.clone();
                    this.follow_style(cx);
                    if had_folding != this.settings.folding {
                        this.follow_folding(cx);
                    }
                    this.follow_toolbar(cx);
                    this.follow_vim_mode(window, cx);
                }
            }),
        ];
        let device = cx.has_global::<DeviceConfig>();
        let device = device.then(|| DeviceConfig::store(cx).clone());
        let device = device.map(|device| {
            cx.observe(&device, |this: &mut Self, _, cx| {
                this.follow_writing_mode(cx)
            })
        });
        let mut view = Self {
            _subscriptions: subscriptions
                .into_iter()
                .chain(of_preview)
                .chain(device)
                .collect(),
            document,
            editor,
            preview,
            writing,
            header,
            _extensions: extensions,
            path,
            outside,
            vault: open_vault.downgrade(),
            workspace,
            settings,
            waiting_folds: Vec::new(),
            has_problem,
            last_mode: NoteMode::default(),
            drop_place: None,
            vim: None,
        };
        if !view.settings.folding {
            view.follow_folding(cx);
        }
        view.follow_toolbar(cx);
        view.follow_writing_mode(cx);
        view.follow_vim_mode(window, cx);
        view.follow_icon(cx);
        view.show_position(position, cx);
        view
    }

    /// The text, whose links show a preview of their notes.
    fn writing_with_spots(&self) -> AnyElement {
        let Some(preview) = self.preview.clone().filter(|_| self.outside.is_none()) else {
            return self.writing.clone().into_any_element();
        };
        let path = Arc::clone(&self.path);
        let find = move |position, cx: &App| {
            let (target, bounds) = preview.read(cx).link_under(position, cx)?;
            let from = path.read().clone();
            Some((HoveredNote::Link { from, target }, bounds))
        };
        NoteSpot::several(self.writing.clone(), find).into_any_element()
    }

    fn follow_toolbar(&mut self, cx: &mut Context<Self>) {
        let is_on = self.settings.markdown_toolbar && self.preview.is_some();
        self.writing
            .update(cx, |note, cx| note.set_selection_bar(is_on, cx));
    }

    fn follow_writing_mode(&mut self, cx: &mut Context<Self>) {
        let is_writing = look::is_writing(cx);
        self.editor
            .update(cx, |editor, cx| editor.set_centers_caret(is_writing, cx));
    }

    fn follow_vim_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let indent = if self.settings.use_spaces {
            " ".repeat(self.settings.tab_size.get() as usize)
        } else {
            "\t".to_owned()
        };
        match (&self.vim, self.settings.vim_mode) {
            (None, true) => {
                let editor = self.editor.clone();
                self.vim = Some(cx.new(|cx| Vim::new(editor, indent, window, cx)));
            }
            (Some(vim), true) => vim.update(cx, |vim, _| vim.set_indent(indent)),
            (Some(vim), false) => {
                vim.update(cx, |vim, cx| vim.turn_off(cx));
                self.vim = None;
            }
            (None, false) => {}
        }
        cx.notify();
    }

    fn follow_folding(&mut self, cx: &mut Context<Self>) {
        let is_on = self.settings.folding;
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_folding(is_on, cx));
        }
    }

    /// Folds what was folded when the tab closed, as soon as the note is parsed. What cannot be
    /// folded there any more stays open.
    fn restore_folds(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else { return };
        if self.waiting_folds.is_empty() || preview.read(cx).document().is_none() {
            return;
        }
        let starts = std::mem::take(&mut self.waiting_folds);
        if !self.settings.folding {
            return;
        }
        let mut folds = preview.read(cx).foldable();
        folds.retain(|fold| starts.contains(&fold.start));
        folds.dedup_by_key(|fold| fold.start);
        let folded = self.editor.update(cx, |editor, cx| editor.fold(folds, cx));
        if let Err(error) = folded {
            log::error!("cannot fold the note as it was: {error}");
        }
    }

    fn has_icon(&self, cx: &App) -> bool {
        let header = self.header.as_ref();
        header.is_some_and(|header| header.read(cx).icon().is_some())
    }

    /// Reads the icon from the properties again. While a large note is being parsed, the last one
    /// stays, as it does while the properties cannot be read.
    fn follow_icon(&mut self, cx: &mut Context<Self>) {
        let (Some(preview), Some(header)) = (&self.preview, &self.header) else {
            return;
        };
        let Some(document) = preview.read(cx).document() else {
            return;
        };
        let icon = match document.frontmatter().map(PropertyMap::from_frontmatter) {
            Some(Ok(properties)) => note_icon(&properties).map(|icon| icon.to_owned().into()),
            Some(Err(_)) => return,
            None => None,
        };
        let had_icon = header.read(cx).icon().cloned();
        if icon != had_icon {
            let changes_height = icon.is_some() != had_icon.is_some();
            header.update(cx, |header, cx| header.set_icon(icon, cx));
            if changes_height {
                let is_at_top = self.editor.read(cx).scroll_top() <= Pixels::ZERO;
                self.follow_style(cx);
                if is_at_top {
                    // The text keeps its place on the screen, which would hide the icon.
                    self.editor
                        .update(cx, |editor, cx| editor.scroll_to(Pixels::ZERO, cx));
                }
            }
        }
    }

    pub(crate) fn header(&self) -> Option<&Entity<NoteHeader>> {
        self.header.as_ref()
    }

    fn follow_style(&mut self, cx: &mut Context<Self>) {
        let style = NoteStyle::get(
            &self.settings,
            header_height(self.header.is_some(), self.has_icon(cx), cx),
            cx,
        );
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_style(style, cx));
        } else {
            let style = style.editor_style().clone();
            self.editor
                .update(cx, |editor, cx| editor.set_style(style, cx));
        }
    }

    fn open_link(
        &mut self,
        _: &Entity<LivePreview>,
        link: &OpenLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let LinkTarget::Footnote { definition, .. } = &link.target {
            if let Some(start) = *definition {
                self.show_range(start..start, cx);
            }
            return;
        }
        let (link, document) = (link.clone(), self.document.clone());
        let workspace = self.workspace.clone();
        // The workspace may have to change this view.
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.open_link_of(&document, link, window, cx);
                })
                .ok();
        });
    }

    pub fn document(&self) -> &Entity<Document> {
        &self.document
    }

    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    /// The view around the text, with the find bar and the suggestions.
    pub fn writing(&self) -> &Entity<NoteEditor> {
        &self.writing
    }

    /// Its Live Preview, with the note as Markdown. `None` for a file that is not a note.
    pub fn preview(&self) -> Option<&Entity<LivePreview>> {
        self.preview.as_ref()
    }

    /// How the note shows. `None` for a file that is not a note.
    pub fn mode(&self, cx: &App) -> Option<NoteMode> {
        let mode = self.writing.read(cx).mode(cx);
        self.preview.as_ref().map(|_| mode)
    }

    pub fn set_mode(&mut self, mode: NoteMode, cx: &mut Context<Self>) {
        self.writing.update(cx, |note, cx| note.set_mode(mode, cx));
    }

    /// Switches between a mode and Live Preview.
    pub fn toggle_mode(&mut self, mode: NoteMode, cx: &mut Context<Self>) {
        if let Some(shown) = self.mode(cx) {
            self.set_mode(shown.toggled(mode), cx);
        }
    }

    fn takes_files(&self, cx: &App) -> bool {
        self.header.is_some() && self.editor.read(cx).accepts_typing()
    }

    /// Asks for pictures on this computer, and puts them after what is selected.
    fn choose_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr!("Add").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(chosen) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Some(files)) if this.takes_files(cx) => {
                    let place = this.editor.read(cx).selections().primary().range().end;
                    this.editor.update(cx, |editor, cx| {
                        editor.set_selections(Selection::caret(place), cx);
                    });
                    let files = files.into_iter().map(Attachment::File);
                    this.attach(files.collect(), place..place, window, cx);
                }
                Ok(_) => {}
                Err(error) => this.report_attachment(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Copies files into the vault, where the settings say, and puts links to them in the place of
    /// `at`. A file of the vault stays where it is.
    fn attach(
        &mut self,
        attachments: Vec<Attachment>,
        at: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open_vault) = self.vault.upgrade() else {
            return;
        };
        let folder = match attachments::folder(&self.settings, &self.path.read()) {
            Ok(folder) => folder,
            Err(error) => return self.report_attachment(&error, cx),
        };
        let vault = open_vault.read(cx).vault().clone();
        let before = self.editor.read(cx).snapshot().clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut files = Vec::new();
            for attachment in attachments {
                let vault = vault.clone();
                let read = cx.background_spawn(async move {
                    match attachment.path_in(&vault) {
                        Some(path) => Ok(Err(path)),
                        None => attachment.read().map(Ok),
                    }
                });
                let added = match read.await {
                    Ok(Ok((name, content))) => {
                        let path = folder.join(&name);
                        let created =
                            open_vault.update(cx, |vault, cx| vault.create_file(path, content, cx));
                        created.await.map_err(anyhow::Error::from)
                    }
                    Ok(Err(path)) => Ok(path),
                    Err(error) => Err(error.into()),
                };
                match added {
                    Ok(file) => files.push(file),
                    Err(error) => {
                        this.update(cx, |this, cx| this.report_attachment(&error, cx))
                            .ok();
                    }
                }
            }
            this.update(cx, |this, cx| {
                if !files.is_empty() {
                    this.link_files(&files, &before, at, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Links files at a range of an older text of the note.
    fn link_files(
        &mut self,
        files: &[VaultPath],
        before: &editor::Snapshot,
        at: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault.upgrade() else {
            return;
        };
        let buffer = self.editor.read(cx).buffer().clone();
        let text = buffer.read(cx).snapshot();
        let links = {
            let snapshot = vault.read(cx).vault().snapshot();
            let (note, style) = (self.path.read(), LinkStyle::of(&text.to_string()));
            let links = files.iter();
            let links = links.map(|file| attachments::link(file, &note, &snapshot, style));
            links.collect::<Vec<_>>()
        };
        let links = links.join(if self.editor.read(cx).is_in_cell() {
            " "
        } else {
            buffer.read(cx).line_ending().as_str()
        });
        let changes = buffer.read(cx).changes_since(before);
        let start = changes.map_offset(at.start, Bias::Left);
        let end = changes.map_offset(at.end, Bias::Right).max(start);
        let selected = self.editor.read(cx).selections().primary().range();
        let is_there = selected == (start..end);
        let edited = if is_there {
            self.writing
                .update(cx, |note, cx| note.replace(start..end, &links, cx))
        } else {
            // The user went on writing somewhere else.
            buffer.update(cx, |buffer, cx| buffer.edit([(start..end, links)], cx))
        };
        if let Err(error) = edited {
            self.report_attachment(&error, cx);
        }
    }

    fn report_attachment(&self, error: &dyn std::fmt::Display, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.report(tr!("The file was not added to the note"), error, cx);
            })
            .ok();
    }

    fn drag_files(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = event.event.position;
        let place = (event.bounds.contains(&position) && self.takes_files(cx))
            .then(|| self.editor.read(cx).offset_for_position(position))
            .flatten()
            .map(|(offset, _)| offset);
        if self.drop_place != place {
            self.drop_place = place;
            cx.notify();
        }
    }

    fn drop_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.drop_place.take() else {
            return;
        };
        window.focus(&self.editor.focus_handle(cx), cx);
        self.editor.update(cx, |editor, cx| {
            editor.set_selections(Selection::caret(place), cx);
        });
        let files = files.paths().iter().cloned().map(Attachment::File);
        self.attach(files.collect(), place..place, window, cx);
        cx.notify();
    }

    fn position(&self, cx: &App) -> NotePosition {
        let editor = self.editor.read(cx);
        let selection = editor.selections().primary();
        let folds = if self.waiting_folds.is_empty() {
            let folded = editor.folded_ranges().into_iter();
            folded.map(|fold| fold.start).collect()
        } else {
            self.waiting_folds.clone()
        };
        let mode = self.writing.read(cx).mode(cx);
        NotePosition {
            anchor: selection.anchor,
            head: selection.head,
            scroll_top: editor.scroll_top().into(),
            folds,
            is_reading: mode == NoteMode::Reading,
            is_source: mode == NoteMode::Source,
        }
    }

    fn show_position(&mut self, position: NotePosition, cx: &mut Context<Self>) {
        let mode = match position {
            NotePosition {
                is_reading: true, ..
            } => NoteMode::Reading,
            NotePosition {
                is_source: true, ..
            } => NoteMode::Source,
            _ => NoteMode::LivePreview,
        };
        self.set_mode(mode, cx);
        self.waiting_folds = position.folds;
        self.restore_folds(cx);
        self.editor.update(cx, |editor, cx| {
            let selection = clipped(editor.snapshot(), position.anchor, position.head);
            editor.set_selections(selection, cx);
            editor.scroll_to(px(position.scroll_top), cx);
        });
    }

    fn notice(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let document = self.document.read(cx);
        let is_read_only = document.is_read_only();
        let (text, actions) = match document.problem() {
            None if !is_read_only => return None,
            None if document.has_set_text_aside() => (
                format!(
                    "{VIEW_ONLY} {}",
                    tr!("What you wrote last was not saved, and a copy of it is kept.")
                ),
                vec![(tr!("Show Copy"), DocumentAction::ShowCopy)],
            ),
            None if self.outside.is_some() => (READ_ONLY_FILE.to_string(), Vec::new()),
            None => (VIEW_ONLY.to_string(), Vec::new()),
            Some(Problem::Failed(error)) => (
                tr!(
                    "This note is not saved. {error}",
                    error = sentence(error.to_string())
                ),
                vec![(tr!("Try Again"), DocumentAction::Save)],
            ),
            Some(Problem::Changed(_)) => (
                tr!("Another program changed this note while you were writing.").to_string(),
                vec![
                    (tr!("Keep Mine"), DocumentAction::KeepText),
                    (tr!("Use Theirs"), DocumentAction::UseFile),
                    (tr!("Keep Both"), DocumentAction::KeepBoth),
                ],
            ),
            Some(Problem::Deleted) if is_read_only && document.has_set_text_aside() => (
                tr!(
                    "This note is no longer in the vault. The text is still here, and a copy of \
                     what you wrote last is kept."
                )
                .to_string(),
                vec![(tr!("Show Copy"), DocumentAction::ShowCopy)],
            ),
            Some(Problem::Deleted) if is_read_only && self.outside.is_some() => (
                tr!("This file is gone. The text is still here.").to_string(),
                Vec::new(),
            ),
            Some(Problem::Deleted) if is_read_only => (
                tr!("This note is no longer in the vault. The text is still here.").to_string(),
                Vec::new(),
            ),
            Some(Problem::Deleted) => (
                tr!("Another program deleted this note. The text is still here.").to_string(),
                vec![(tr!("Restore Note"), DocumentAction::KeepText)],
            ),
        };
        let tone = match document.problem().is_some() || document.has_set_text_aside() {
            true => Tone::Warning,
            false => Tone::Secondary,
        };
        let theme = cx.theme();
        let buttons = actions
            .into_iter()
            .enumerate()
            .map(|(index, (label, action))| {
                let document = self.document.clone();
                Button::new(("notice", index), label)
                    .variant(ButtonVariant::Outline)
                    .size(ControlSize::Mini)
                    .on_click(move |_, window, cx| {
                        document.update(cx, |document, cx| match action {
                            DocumentAction::ShowCopy => {
                                window.dispatch_action(Box::new(ShowRecoveredTexts), cx);
                            }
                            DocumentAction::Save => document.save(cx),
                            DocumentAction::KeepText => document.keep_text(cx),
                            DocumentAction::UseFile => document.use_file(cx),
                            DocumentAction::KeepBoth => document.keep_both(cx),
                        });
                    })
            });
        Some(
            div()
                .debug_selector(|| "note-notice".into())
                .child(spoken("note-notice", text.clone()))
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(rems_from_px(8.))
                .px(rems_from_px(16.))
                .py(rems_from_px(8.))
                .border_b_1()
                .border_color(theme.colors.border)
                .child(
                    div()
                        .flex_1()
                        .min_w(rems_from_px(160.))
                        .text_size(theme.metrics.font_size)
                        .text_color(tone.color(theme))
                        .child(text),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(rems_from_px(8.))
                        .children(buttons),
                ),
        )
    }
}

impl Item for NoteView {
    fn title(&self, _: &App) -> SharedString {
        title(&self.path.read()).to_owned().into()
    }

    fn state(&self, cx: &App) -> Value {
        self.position(cx).into()
    }

    fn show_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let selection = clipped(editor.snapshot(), range.start, range.end);
            editor.set_selections(selection, cx);
            editor.scroll_to_offset(selection.anchor, cx);
        });
    }

    fn show_title(&mut self, cx: &mut Context<Self>) {
        if let Some(header) = &self.header {
            header.update(cx, |header, _| header.wait_for_name());
        }
    }

    fn has_problem(&self, _: &App) -> bool {
        self.has_problem
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.document.read(cx).is_unsaved(cx)
    }

    fn source(&self, _: &App) -> Option<EntityId> {
        Some(self.document.entity_id())
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.document.update(cx, |document, cx| document.flush(cx))
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.vault
            .update(cx, |vault, _| vault.leave_to_draft(&self.document))
            .ok();
    }
}

fn header_height(is_markdown: bool, has_icon: bool, cx: &App) -> Pixels {
    match is_markdown {
        true => NoteHeader::height(has_icon, cx),
        false => Pixels::ZERO,
    }
}

/// Has Tab insert spaces while the settings say so.
fn indent_with_spaces(
    editor: &Entity<Editor>,
    settings: &Entity<SettingsStore<VaultSettings>>,
    cx: &mut App,
) {
    let (this, settings) = (editor.downgrade(), settings.downgrade());
    let insert = move |_: &InsertTab, _: &mut Window, cx: &mut App| {
        let settings = settings.read_with(cx, |settings, _| settings.get().editor.clone());
        let Ok(EditorSettings {
            use_spaces: true,
            tab_size,
            ..
        }) = settings
        else {
            return cx.propagate();
        };
        let spaces = " ".repeat(tab_size.get() as usize);
        this.update(cx, |editor, cx| {
            if editor.accepts_typing() {
                editor.insert(&spaces, EditKind::Typing, cx);
            }
        })
        .ok();
    };
    editor.update(cx, |editor, cx| editor.on_action(insert, cx));
}

/// Attaches the pictures and files that are pasted. Text is left to the editor.
fn attach_what_is_pasted(editor: &Entity<Editor>, cx: &mut Context<NoteView>) {
    let this = cx.weak_entity();
    let paste = move |_: &Paste, window: &mut Window, cx: &mut App| {
        let item = cx.read_from_clipboard();
        let attachments = item.as_ref().map(Attachment::from_clipboard);
        let attachments = attachments.unwrap_or_default();
        if attachments.is_empty() {
            return cx.propagate();
        }
        let is_text =
            item.is_some_and(|item| matches!(item.entries(), [ClipboardEntry::String(_)]));
        this.update(cx, |this, cx| {
            if this.takes_files(cx) {
                let selected = this.editor.read(cx).selections().primary().range();
                this.attach(attachments, selected, window, cx);
            } else if is_text {
                cx.propagate();
            }
        })
        .ok();
    };
    editor.update(cx, |editor, cx| editor.on_action(paste, cx));
}

/// Lets the person choose pictures from this computer where a command inserts one.
fn choose_what_is_inserted(editor: &Entity<Editor>, cx: &mut Context<NoteView>) {
    let this = cx.weak_entity();
    let insert = move |_: &InsertImage, window: &mut Window, cx: &mut App| {
        this.update(cx, |this, cx| {
            if this.takes_files(cx) {
                this.choose_pictures(window, cx);
            }
        })
        .ok();
    };
    editor.update(cx, |editor, cx| editor.on_action(insert, cx));
}

/// The line where dragged files go when the user lets go of them.
fn drop_mark(editor: Entity<Editor>, place: usize) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, cx| {
            if let Some(caret) = editor.read(cx).caret_bounds(place, Bias::Right) {
                let line = Bounds::new(caret.origin, size(DROP_MARK_WIDTH, caret.size.height));
                window.paint_quad(fill(line, cx.theme().colors.accent));
            }
        },
    )
    .absolute()
    .size_0()
}

/// Tabs with notes, and with other files that are text.
pub(crate) fn note_kind() -> ItemKind {
    ItemKind::new(NoteView::KIND, tr!("Note"), open).opens(is_text)
}

/// In a vault only `.md` is a note.
pub(crate) fn is_outside_markdown(path: &VaultPath) -> bool {
    let extension = path.split_extension().1;
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("markdown"))
}

pub(crate) fn is_text(path: &VaultPath) -> bool {
    const TEXT: &[&str] = &[
        "md", "markdown", "txt", "json", "css", "js", "ts", "html", "xml", "yaml", "yml", "toml",
        "csv",
    ];
    let extension = path.split_extension().1;
    extension.is_some_and(|extension| TEXT.iter().any(|text| extension.eq_ignore_ascii_case(text)))
}

pub(crate) fn open(
    request: OpenItem,
    window: &mut Window,
    cx: &mut App,
) -> Task<anyhow::Result<Entity<NoteView>>> {
    let OpenItem {
        location,
        vault,
        workspace,
    } = request;
    let Some(path) = location.path else {
        return Task::ready(Err(anyhow::anyhow!(tr!("the tab names no note"))));
    };
    let position = NotePosition::from(&location.state);
    let document = vault.update(cx, |vault, cx| vault.open_document(&path, cx));
    let view = move |document, window: &mut Window, cx: &mut App| {
        cx.new(|cx| NoteView::new(document, position, vault, workspace, window, cx))
    };
    if let Some(document) = document.clone().now_or_never() {
        return Task::ready(match document {
            Ok(document) => Ok(view(document, window, cx)),
            Err(error) => Err(error.into()),
        });
    }
    window.spawn(cx, async move |cx| {
        let document = document.await?;
        cx.update(|window, cx| view(document, window, cx))
    })
}

fn show_copy(event: &DocumentEvent, workspace: &Workspace, cx: &mut App) {
    match event {
        DocumentEvent::CopySaved(copy) => {
            let text = tr!("Your version is in “{copy}”", copy = title(copy));
            workspace.show_toast(Toast::new(ToastKind::Success, text), cx);
        }
        DocumentEvent::CopyFailed(error) => {
            workspace.report(tr!("The copy was not saved"), &**error, cx);
        }
    }
}

/// The name of a file as people see it: a note without its extension.
pub fn title(path: &VaultPath) -> &str {
    if path.is_markdown() {
        path.split_extension().0
    } else {
        path.name()
    }
}

/// The text may be shorter than it was when the offsets were stored.
fn clipped(text: &editor::Snapshot, anchor: usize, head: usize) -> Selection {
    let clip = |offset: usize| text.clip_offset(offset.min(text.len()), Bias::Left);
    Selection::new(clip(anchor), clip(head))
}

#[derive(Clone, Copy)]
enum DocumentAction {
    Save,
    KeepText,
    UseFile,
    KeepBoth,
    ShowCopy,
}

/// Finds the picture that a destination in a note refers to: a web address, or a file of the vault.
pub(crate) fn find_image(vault: &Vault, note: &VaultPath, destination: &str) -> Option<Resource> {
    if destination.contains("://") {
        return Some(Resource::Uri(destination.to_owned().into()));
    }
    let path = find_picture(vault, note, destination)?;
    let location = vault.location().join(path.as_str());
    Some(Resource::Path(location.into()))
}

impl Focusable for NoteView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let header = self.header.as_ref();
        match header.filter(|header| header.read(cx).waits_for_name()) {
            Some(header) => header.focus_handle(cx),
            None => self.editor.focus_handle(cx),
        }
    }
}

impl Render for NoteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notice = self.notice(cx);
        let picture = look::shows_page_picture(cx)
            .then(|| theme_picture(Hook::MarkdownSurface, cx))
            .flatten();
        // A drag that leaves the window or is cancelled tells nobody.
        let drop_place = self.drop_place.filter(|_| cx.has_active_drag());
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(notice)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(Self::drag_files))
                    .on_drop(cx.listener(Self::drop_files))
                    .children(picture)
                    .child(self.writing_with_spots())
                    .children(drop_place.map(|place| drop_mark(self.editor.clone(), place)))
                    .child(Scrollbar::of_editor("note-scrollbar", self.editor.clone())),
            )
            .children(self.vim.clone())
    }
}
