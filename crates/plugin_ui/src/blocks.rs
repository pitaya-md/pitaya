//! What plugins make of the blocks of a note, drawn in place of their source.
//!
//! A plugin never holds up typing: the source shows, or the last result, until the plugin answers.

use std::{ops::Range, rc::Rc, time::Duration};

use dom_view::{DomView, Sizing};
use editor::{Decoration, DecorationSet, Selection, Snapshot, Widget, WidgetContext};
use gpui::{
    AnyElement, App, AppContext, AsyncWindowContext, Context, Entity, Focusable,
    InteractiveElement, IntoElement, ParentElement, Styled, Subscription, Task, WeakEntity, Window,
    div,
};
use language::tr;
use markdown_ui::{MenuSource, SuggestionSource};
use plugin_host::{PluginId, SectionInfo, dom::NodeId};
use plugin_vault::plugin_path;
use ui::{Button, ControlSize, IconName};
use workspace::ShownNote;

use crate::{
    menu::EditorMenu,
    plugins::{Plugins, Section},
    suggestions::PluginSuggestions,
};

const GROUP: &str = "plugin-block";

/// How long the source of a block has to stay the same before a plugin draws it again.
const PAUSE: Duration = Duration::from_millis(250);

/// The blocks of one shown note that plugins draw.
pub struct PluginBlocks {
    note: ShownNote,
    plugins: Entity<Plugins>,
    /// Names the note to plugins, as one rendering of a document.
    note_id: u32,
    /// The note itself holds it weakly.
    _suggestions: Rc<dyn SuggestionSource>,
    _menu: Rc<dyn MenuSource>,
    blocks: Vec<Block>,
    next_key: u64,
    _subscriptions: Vec<Subscription>,
}

/// What a plugin's result depends on.
#[derive(Clone, PartialEq)]
struct Source {
    html: String,
    processors: Vec<PluginId>,
}

struct Block {
    source: Source,
    language: Option<String>,
    /// Whole lines, without the last line break.
    range: Range<usize>,
    /// The last result. It stays while the block is drawn again.
    drawn: Option<Drawn>,
    /// The sections that plugins work on now.
    waiting: Vec<u32>,
    /// The sections that their plugins have left as they were, but can still change.
    unchanged: Vec<Made>,
    /// Those of them that changed while the block was drawn.
    changed_late: Vec<u32>,
    _task: Option<Task<()>>,
}

/// What a plugin made of a section.
struct Made {
    plugin: PluginId,
    node: NodeId,
    section: Section,
}

/// What the plugins made of a block, one after the other.
#[derive(Default)]
struct Processed {
    changed: Vec<Made>,
    unchanged: Vec<Made>,
}

struct Drawn {
    key: u64,
    view: Entity<DomView>,
    sections: Vec<Section>,
}

impl PluginBlocks {
    pub(crate) fn attach(note: ShownNote, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let plugins = Plugins::of(&note.vault, cx);
        cx.new(|cx| Self::new(note, plugins, window, cx))
    }

    fn new(
        note: ShownNote,
        plugins: Entity<Plugins>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note_id = plugins.update(cx, |plugins, _| plugins.note_id());
        let subscriptions = vec![
            cx.observe_in(&note.preview, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.observe_in(&plugins, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
        ];
        let suggestions: Rc<dyn SuggestionSource> =
            Rc::new(PluginSuggestions::new(&note, plugins.clone()));
        let menu: Rc<dyn MenuSource> = Rc::new(EditorMenu::new(&note, plugins.clone()));
        note.writing.update(cx, |writing, cx| {
            writing.add_suggestions(&suggestions, cx);
            writing.add_menu_items(&menu);
        });
        let mut this = Self {
            note,
            plugins,
            note_id,
            _suggestions: suggestions,
            _menu: menu,
            blocks: Vec::new(),
            next_key: 0,
            _subscriptions: subscriptions,
        };
        this.follow(window, cx);
        this
    }

    /// The results that show now, in the order of the note.
    pub fn views(&self) -> impl Iterator<Item = &Entity<DomView>> {
        self.blocks
            .iter()
            .filter_map(|block| Some(&block.drawn.as_ref()?.view))
    }

    /// Whether a plugin still works on a block.
    pub fn is_waiting(&self) -> bool {
        self.blocks.iter().any(|block| block._task.is_some())
    }

    /// The blocks of the note that a plugin processes, as they are now. `None` while the preview
    /// is behind the text.
    fn sources(&self, cx: &App) -> Option<(Snapshot, Vec<Block>)> {
        let (document, text) = self.note.preview.read(cx).current_document(cx)?;
        let plugins = self.plugins.read(cx);
        if !plugins.has_processors() {
            return Some((text, Vec::new()));
        }
        let source = text.to_string();
        let blocks = plugin_notes::blocks(document, &source).filter_map(|block| {
            let processors = plugins.processors_of(block.language());
            if processors.is_empty() {
                return None;
            }
            let range = block.range();
            let start = text.line_range(text.row_at(range.start)).start;
            let end = text.line_range(text.row_at(range.end)).end;
            Some(Block {
                source: Source {
                    html: block.html(),
                    processors,
                },
                language: block.language().map(str::to_owned),
                range: start..end,
                drawn: None,
                waiting: Vec::new(),
                unchanged: Vec::new(),
                changed_late: Vec::new(),
                _task: None,
            })
        });
        let blocks = blocks.collect();
        Some((text, blocks))
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, mut blocks)) = self.sources(cx) else {
            return;
        };
        if blocks.is_empty() && self.blocks.is_empty() {
            return;
        }
        let mut old: Vec<_> = std::mem::take(&mut self.blocks)
            .into_iter()
            .map(Some)
            .collect();
        let mut matched = vec![false; blocks.len()];
        for (block, matched) in blocks.iter_mut().zip(&mut matched) {
            let same = old
                .iter_mut()
                .find(|old| old.as_ref().is_some_and(|old| old.source == block.source));
            if let Some(same) = same.and_then(Option::take) {
                let range = std::mem::take(&mut block.range);
                *block = Block { range, ..same };
                *matched = true;
            }
        }
        let mut rest = old.into_iter().flatten();
        let mut unmatched: Vec<_> = matched
            .iter()
            .enumerate()
            .filter_map(|(index, matched)| (!matched).then_some(index))
            .collect();
        for index in unmatched.drain(..) {
            let block = &mut blocks[index];
            let before = rest.find(|old| old.language == block.language);
            let is_edit = before.is_some();
            block.drawn = before.and_then(|before| before.drawn);
            block._task = Some(self.draw(block.source.clone(), is_edit, window, cx));
        }
        self.blocks = blocks;
        self.show(&text, cx);
    }

    /// Has the plugins work on a block, one after the other.
    fn draw(
        &self,
        source: Source,
        is_edit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            if is_edit {
                cx.background_executor().timer(PAUSE).await;
            }
            let result = Self::process(&this, &source, cx).await;
            this.update_in(cx, |this, window, cx| {
                this.finish(&source, result, window, cx);
            })
            .ok();
        })
    }

    /// The last section that changed is the one to show, and it needs those before it.
    async fn process(
        this: &WeakEntity<Self>,
        source: &Source,
        cx: &mut AsyncWindowContext,
    ) -> Option<Processed> {
        let mut html = source.html.clone();
        let mut processed = Processed::default();
        for plugin in &source.processors {
            let sent = this.update(cx, |this, cx| {
                let blocks = cx.weak_entity();
                let path = plugin_path(this.note.document.read(cx).path())?;
                let note = this.note_id;
                let sent = this.plugins.update(cx, |plugins, _| {
                    plugins.render_section(plugin, note, path, html.clone(), blocks)
                });
                let (section, call) = sent?;
                let id = section.id;
                let mut blocks = this.blocks.iter_mut();
                if let Some(block) = blocks.find(|block| block.source == *source) {
                    block.waiting.push(id);
                }
                Some((section, call))
            });
            let Some((section, call)) = sent.ok()? else {
                continue;
            };
            let answer = call.wait().await;
            let caught_up = this.read_with(cx, |this, cx| this.plugins.read(cx).caught_up());
            caught_up.ok()?.await;
            match answer {
                Ok(rendered) => {
                    let (document, node) = (section.document.clone(), rendered.node);
                    let made = Made {
                        plugin: plugin.clone(),
                        node,
                        section,
                    };
                    if rendered.changed {
                        html = document.read_with(cx, |copy, _| copy.document().inner_html(node));
                        processed.changed.push(made);
                    } else {
                        processed.unchanged.push(made);
                    }
                }
                Err(error) => log::warn!("plugin {plugin} did not draw a block: {error}"),
            }
        }
        Some(processed)
    }

    fn drawn(
        &mut self,
        made: Vec<Made>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Drawn> {
        let last = made.last()?;
        let (plugin, node) = (last.plugin.clone(), last.node);
        let document = last.section.document.clone();
        let resources = self.plugins.read(cx).resources(&plugin)?;
        let view = cx.new(|cx| DomView::new(document, node, Sizing::Fit, resources, window, cx));
        self.plugins
            .update(cx, |plugins, cx| plugins.shows(&plugin, &view, cx));
        self.next_key += 1;
        Some(Drawn {
            key: self.next_key,
            view,
            sections: made.into_iter().map(|made| made.section).collect(),
        })
    }

    /// Shows a section that its plugin changed after all. What another plugin has made of the block
    /// stays, because this section does not have it.
    pub(crate) fn section_changed(
        &mut self,
        section: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.blocks.iter().enumerate().find_map(|(index, block)| {
            let mut unchanged = block.unchanged.iter();
            let place = unchanged.position(|made| made.section.id == section)?;
            Some((index, place))
        });
        let Some((index, place)) = place else {
            let mut blocks = self.blocks.iter_mut();
            if let Some(block) = blocks.find(|block| block.waiting.contains(&section)) {
                block.changed_late.push(section);
            }
            return;
        };
        if self.blocks[index].drawn.is_some() {
            return;
        }
        let made = self.blocks[index].unchanged.remove(place);
        self.blocks[index].drawn = self.drawn(vec![made], window, cx);
        self.show_now(cx);
    }

    fn finish(
        &mut self,
        source: &Source,
        result: Option<Processed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut waiting = self.blocks.iter_mut();
        let Some(index) =
            waiting.position(|block| block.source == *source && block._task.is_some())
        else {
            return;
        };
        let Processed {
            mut changed,
            mut unchanged,
        } = result.unwrap_or_default();
        if changed.is_empty() {
            let late = &self.blocks[index].changed_late;
            let mut sections = unchanged.iter();
            let late = sections.position(|made| late.contains(&made.section.id));
            changed.extend(late.map(|place| unchanged.remove(place)));
        }
        let drawn = self.drawn(changed, window, cx);
        let block = &mut self.blocks[index];
        block.drawn = drawn;
        block.unchanged = unchanged;
        block.changed_late.clear();
        block.waiting.clear();
        block._task = None;
        self.show_now(cx);
    }

    /// The ranges are those of the text that the preview has seen last, which `follow` brings up to
    /// date when there is a newer one.
    fn show_now(&self, cx: &mut Context<Self>) {
        let editor = self.note.preview.read(cx).editor();
        let text = editor.read(cx).buffer().read(cx).snapshot();
        let mut blocks = self.blocks.iter();
        if blocks.all(|block| block.range.end <= text.len()) {
            self.show(&text, cx);
        }
    }

    fn show(&self, text: &Snapshot, cx: &mut Context<Self>) {
        let decorations = self.blocks.iter().filter_map(|block| {
            let drawn = block.drawn.as_ref()?;
            let widget = widget(drawn.key, drawn.view.clone());
            let range = block.range.clone();
            Some(
                Decoration::replace_lines(range.clone(), widget)
                    .revealed_by(range)
                    .alone(),
            )
        });
        match DecorationSet::new(text, decorations) {
            Ok(decorations) => {
                let editor = self.note.preview.read(cx).editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.set_decorations(self.note.layer, decorations, cx);
                });
            }
            Err(error) => log::error!("the blocks of plugins cannot show: {error}"),
        }
        cx.notify();
    }

    pub(crate) fn section_info(&self, section: u32, cx: &App) -> Option<SectionInfo> {
        let block = self.blocks.iter().find(|block| {
            let drawn = block.drawn.iter().flat_map(|drawn| &drawn.sections);
            let unchanged = block.unchanged.iter().map(|made| &made.section);
            block.waiting.contains(&section)
                || drawn.chain(unchanged).any(|known| known.id == section)
        })?;
        let editor = self.note.preview.read(cx).editor();
        let text = editor.read(cx).buffer().read(cx).snapshot();
        let row = |offset: usize| text.row_at(offset.min(text.len()));
        Some(SectionInfo {
            line_start: row(block.range.start),
            line_end: row(block.range.end),
            text: text.to_string(),
        })
    }
}

/// Shows the source, which a click on the block does not, because the plugin gets that.
fn edit_button(key: u64, context: &WidgetContext) -> impl IntoElement + use<> {
    let (editor, start) = (context.editor.clone(), context.range.start);
    let button = Button::icon_only(
        ("edit-plugin-block", key),
        IconName::Pencil,
        tr!("Edit Block"),
    )
    .size(ControlSize::Mini)
    .on_click(move |_, window, cx| {
        editor.focus_handle(cx).focus(window, cx);
        editor.update(cx, |editor, cx| {
            editor.set_selections(Selection::caret(start), cx);
        });
    });
    div()
        .absolute()
        .top_0()
        .right_0()
        .invisible()
        .group_hover(GROUP, |style| style.visible())
        .child(button)
}

fn widget(key: u64, view: Entity<DomView>) -> Widget {
    Widget::new(("plugin-block", key), move |context, _, _| -> AnyElement {
        let edit = (!context.is_reading).then(|| edit_button(key, context));
        div()
            .id(("plugin-block", key))
            .group(GROUP)
            .relative()
            .w(context.available_width)
            .block_mouse_except_scroll()
            .child(view.clone())
            .children(edit)
            .into_any_element()
    })
}
