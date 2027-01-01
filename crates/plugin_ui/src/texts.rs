//! The texts that plugins show in place of others in a note, such as an arrow for `->`, and those
//! that they give another look.
//!
//! The plugin finds them, so they come a moment after an edit. Those of the text before stay until
//! then and move with it.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
    time::Duration,
};

use editor::{Decoration, DecorationSet, Editor, Snapshot, Widget};
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Subscription, Task, Window, div, px, size,
};
use plugin_host::TextSurface;
use plugin_looks::{Looks, Part, Shown, ShownPart, TextWriter, ask, drawn, shown_in, texts};
use theme::TextLook;
use ui::ThemeContext;
use workspace::{OpenVault, ShownNote};

use crate::{marks::mark_style, plugins::Plugins, run_widget::run_widget};

/// How long the texts of one plugin wait for those of the others, so that all change together.
const PATIENCE: Duration = Duration::from_millis(100);

pub(crate) struct PluginTexts {
    note: ShownNote,
    surface: TextSurface,
    plugins: Entity<Plugins>,
    writers: Vec<Writer>,
    /// Runs while some plugins have answered and others have not.
    waiting: Option<Task<()>>,
    /// Whether a plugin took too long, so that nobody waits for it.
    is_late: bool,
    shows_any: bool,
    /// In the theme that shows, once a class is used.
    looks: Option<Looks>,
    _subscriptions: [Subscription; 4],
}

/// A plugin that shows other texts.
struct Writer {
    plugin: TextWriter,
    /// What shows in each text of the note.
    known: HashMap<Arc<str>, Vec<Shown>>,
    asking: Option<Task<()>>,
}

impl PluginTexts {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        let editor = note.preview.read(cx).editor().clone();
        cx.new(|cx| {
            let subscriptions = [
                cx.observe(&editor, |this: &mut Self, editor, cx| {
                    if surface(&editor, cx) != this.surface {
                        this.follow(cx);
                    }
                }),
                cx.observe(&note.preview, |this: &mut Self, _, cx| this.follow(cx)),
                cx.observe(&plugins, |this, _, cx| this.follow(cx)),
                ui::observe_theme(cx, |this: &mut Self, cx| {
                    this.looks = None;
                    this.follow(cx);
                }),
            ];
            let mut this = Self {
                note,
                surface: surface(&editor, cx),
                plugins,
                writers: Vec::new(),
                waiting: None,
                is_late: false,
                shows_any: false,
                looks: None,
                _subscriptions: subscriptions,
            };
            this.follow(cx);
            this
        })
    }

    fn follow_writers(&mut self, cx: &App) {
        let mut before = std::mem::take(&mut self.writers);
        let now = self.plugins.read(cx).text_writers().into_iter();
        let now = now.map(|plugin| {
            let same = before
                .iter()
                .position(|writer| writer.plugin.rules == plugin.rules);
            same.map_or_else(
                || Writer {
                    plugin,
                    known: HashMap::new(),
                    asking: None,
                },
                |index| before.swap_remove(index),
            )
        });
        self.writers = now.collect();
        let surface = surface(self.note.preview.read(cx).editor(), cx);
        if surface != self.surface {
            self.surface = surface;
            for writer in &mut self.writers {
                writer.known.clear();
                writer.asking = None;
            }
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.follow_writers(cx);
        if self.writers.is_empty() && !self.shows_any {
            return;
        }
        let Some((document, note)) = self.note.preview.read(cx).current_document(cx) else {
            return;
        };
        if self.writers.is_empty() {
            return self.show(&note, &[], cx);
        }
        let texts = texts(document, |range| note.slice(range).into());
        let surface = self.surface;
        for writer in &mut self.writers {
            writer.follow(&texts, surface, cx);
        }
        let behind = self.writers.iter().filter(|writer| writer.asking.is_some());
        let behind = behind.count();
        if behind == 0 {
            self.waiting = None;
            self.is_late = false;
        } else if !self.is_late {
            if behind < self.writers.len() && self.waiting.is_none() {
                self.wait(cx);
            }
            return;
        }
        self.show(&note, &texts, cx);
    }

    fn wait(&mut self, cx: &mut Context<Self>) {
        let patience = cx.background_executor().timer(PATIENCE);
        self.waiting = Some(cx.spawn(async move |this, cx| {
            patience.await;
            this.update(cx, |this, cx| {
                this.is_late = true;
                this.follow(cx);
            })
            .ok();
        }));
    }

    fn show(&mut self, note: &Snapshot, texts: &[(Arc<str>, usize)], cx: &mut Context<Self>) {
        let mut places = HashMap::new();
        let mut decorations = Vec::new();
        let known = self.writers.iter().map(|writer| &writer.known);
        for (range, part) in shown_in(texts, known) {
            match part {
                Part::Text(text) => {
                    let text = SharedString::from(text);
                    let place = places.entry(text.clone()).or_insert(0_usize);
                    *place += 1;
                    let decoration = Decoration::replace(range.clone(), widget(*place, &text));
                    decorations.push(decoration.revealed_by(range));
                }
                Part::Classes(classes) => {
                    let looks = &mut self.looks;
                    let looks = looks.get_or_insert_with(|| Looks::new(cx.theme().source()));
                    let look = looks.get(&classes);
                    if *look != TextLook::default() {
                        decorations.push(Decoration::mark(range, mark_style(look)));
                    }
                }
                Part::Runs(runs) => {
                    let looks = &mut self.looks;
                    let looks = looks.get_or_insert_with(|| Looks::new(cx.theme().source()));
                    let runs: Vec<_> = runs.iter().map(|run| drawn(run, looks)).collect();
                    let text: String = runs.iter().map(|run| run.text.as_ref()).collect();
                    let text = SharedString::from(text);
                    let place = places.entry(text.clone()).or_insert(0_usize);
                    *place += 1;
                    let preview = self.note.preview.downgrade();
                    let widget = run_widget(*place, &text, runs, preview);
                    let decoration = Decoration::replace(range.clone(), widget);
                    decorations.push(decoration.revealed_by(range));
                }
            }
        }
        self.shows_any = !decorations.is_empty();
        match DecorationSet::new(note, decorations) {
            Ok(decorations) => {
                let editor = self.note.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.note.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the texts of plugins cannot show: {error}"),
        }
    }
}

impl Writer {
    /// Asks the plugin about the texts that are new, unless it has not answered yet.
    fn follow(
        &mut self,
        texts: &[(Arc<str>, usize)],
        surface: TextSurface,
        cx: &mut Context<PluginTexts>,
    ) {
        if self.asking.is_some() {
            return;
        }
        let missing = texts.iter().map(|(text, _)| text);
        let missing: HashSet<_> = missing
            .filter(|text| !self.known.contains_key(*text))
            .cloned()
            .collect();
        if missing.is_empty() {
            if self.known.len() > texts.len() {
                let used: HashSet<_> = texts.iter().map(|(text, _)| text).collect();
                self.known.retain(|text, _| used.contains(text));
            }
            return;
        }
        let (rules, plugin) = (self.plugin.rules, self.plugin.clone());
        let asked = cx.background_spawn(ask(plugin, missing, surface));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let known = asked.await;
            this.update(cx, |this, cx| {
                let mut writers = this.writers.iter_mut();
                if let Some(writer) = writers.find(|writer| writer.plugin.rules == rules) {
                    writer.known.extend(known);
                    writer.asking = None;
                }
                this.follow(cx);
            })
            .ok();
        }));
    }
}

/// What the plugins show in place of parts of a note and how others look, in order. They have the
/// looks of the light theme, as every exported note. A plugin that fails shows nothing.
pub fn shown_texts(
    vault: &Entity<OpenVault>,
    note: Arc<str>,
    cx: &mut App,
) -> Task<Vec<(Range<usize>, ShownPart)>> {
    let writers = Plugins::of(vault, cx).read(cx).text_writers();
    cx.background_spawn(plugin_looks::shown_texts(writers, note))
}

fn surface(editor: &Entity<Editor>, cx: &App) -> TextSurface {
    match editor.read(cx).is_reading() {
        true => TextSurface::ReadingView,
        false => TextSurface::LivePreview,
    }
}

/// `place` counts the places in the note that show this text.
fn widget(place: usize, text: &SharedString) -> Widget {
    let key = SharedString::from(format!("plugin-text-{place}-{text}"));
    let width = text.chars().count() as f32 * 8.;
    let text = text.clone();
    let name = key.clone();
    let widget = Widget::new(key, move |_, _, _| {
        let selector = name.clone();
        div()
            .debug_selector(move || selector.into())
            .whitespace_nowrap()
            .child(text.clone())
            .into_any_element()
    });
    widget.estimated_size(size(px(width), px(20.)))
}
