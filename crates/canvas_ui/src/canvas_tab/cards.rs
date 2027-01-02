use std::time::SystemTime;

use gpui::{App, AppContext, Context, Edges, Entity, Pixels, SharedString, Task, Window, px};
use json_canvas::{Content, Node};
use language::tr;
use markdown_ui::Subpath;
use ui::IconName;
use vault::VaultPath;
use workspace::{CardText, NoteText, note_title};

use super::CanvasTab;

/// How many cards keep their text. Those in view always do.
const MOST_KEPT: usize = 64;
/// How many texts a frame lays out for the first time, so that none takes long.
const MOST_AT_ONCE: usize = 6;
/// The size of the text, in pixels, steps by this much. Each size needs pictures of its letters.
const TEXT_STEP: f32 = 0.5;
const TEXT_SIZE: f32 = 16.;
pub(super) const PADDING: Edges<f32> = Edges {
    top: 12.,
    right: 16.,
    bottom: 12.,
    left: 16.,
};
const LONGEST_NAME: usize = 120;

/// What a card with text has in memory.
pub(super) struct Card {
    content: Content,
    state: State,
    /// Of the file, to tell when it is another one.
    modified: Option<SystemTime>,
    last_shown: u64,
}

enum State {
    /// The note is read in the background.
    Reading {
        _task: Task<()>,
    },
    /// The text is there and is laid out when there is time.
    Read(NoteText),
    Shown {
        text: SharedString,
        view: Entity<CardText>,
    },
    Empty,
    /// There is no such note, or no such heading or block in it.
    Missing,
}

/// What shows in a card.
pub(super) enum Inside {
    Text(Entity<CardText>),
    /// A few words in the middle, and an icon above them.
    Words(Option<IconName>, SharedString),
    Nothing,
}

impl Card {
    pub fn shows(&self, content: &Content) -> bool {
        self.content == *content
    }

    pub fn text(&self) -> Option<&str> {
        match &self.state {
            State::Shown { text, .. } => Some(text),
            State::Read(note) => Some(&note.text),
            _ => None,
        }
    }
}

/// The file of a card, when its path is one inside of the vault.
pub(super) fn file_of(node: &Node) -> Option<(VaultPath, Option<&str>)> {
    match &node.content {
        Content::File { path, subpath } => Some((VaultPath::parse(path).ok()?, subpath.as_deref())),
        _ => None,
    }
}

pub(super) fn subpath_of(subpath: &str) -> Subpath {
    match subpath.strip_prefix('^') {
        Some(block) => Subpath::Block(block.to_owned()),
        None => Subpath::Heading(subpath.to_owned()),
    }
}

/// What stands for a card that is too small for its text, and above one with a file.
pub(super) fn name_of(node: &Node) -> SharedString {
    let name = match &node.content {
        Content::Text(text) => first_words(text),
        Content::File { path, subpath } => {
            let name = match VaultPath::parse(path) {
                Ok(path) => note_title(&path).to_owned(),
                Err(_) => path.clone(),
            };
            match subpath {
                Some(subpath) => format!("{name} › {}", subpath.trim_start_matches('^')),
                None => name,
            }
        }
        Content::Link(address) => host_of(address).to_owned(),
        Content::Group { label, .. } => label.clone().unwrap_or_default(),
        Content::Unknown(kind) => tr!("Unknown card: {kind}"),
    };
    let end = name.floor_char_boundary(LONGEST_NAME);
    name[..end].replace(['\n', '\r'], " ").into()
}

fn first_words(text: &str) -> String {
    let marks = ['#', '>', '-', '*', '+', '`', '=', '_', ' ', '\t'];
    let lines = text.lines().map(|line| line.trim_matches(marks));
    let line = lines.into_iter().find(|line| !line.is_empty());
    line.unwrap_or_default().to_owned()
}

fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// How large text is at a zoom, in steps.
pub(super) fn text_zoom(zoom: f64) -> f32 {
    let size = zoom as f32 * TEXT_SIZE;
    (size / TEXT_STEP).round().max(1.) * TEXT_STEP / TEXT_SIZE
}

impl CanvasTab {
    /// Gets ready what shows in the cards in view. Whether some have to wait for the next frame.
    pub(super) fn prepare(
        &mut self,
        in_view: &[usize],
        zoom: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.now += 1;
        let mut made = 0;
        let mut waits = false;
        for &place in in_view {
            let node = &self.canvas.nodes[place];
            let note = file_of(node).filter(|(path, _)| path.is_markdown());
            let is_text = matches!(node.content, Content::Text(_)) || note.is_some();
            if !is_text {
                continue;
            }
            if !self.cards.contains_key(&node.id) {
                let card = self.start(node.clone(), note.map(|(path, _)| path), cx);
                self.cards.insert(self.canvas.nodes[place].id.clone(), card);
            }
            let Some(card) = self.cards.get_mut(&self.canvas.nodes[place].id) else {
                continue;
            };
            card.last_shown = self.now;
            if let State::Read(note) = &card.state {
                if made == MOST_AT_ONCE {
                    waits = true;
                    continue;
                }
                made += 1;
                let (vault, workspace) = (self.vault.clone(), self.workspace.clone());
                let (text, path) = (note.text.clone(), note.path.clone());
                let view = cx.new(|cx| {
                    CardText::new(&text, path, vault, workspace, Edges::default(), window, cx)
                });
                card.state = State::Shown {
                    text: text.into(),
                    view,
                };
            }
            if let State::Shown { view, .. } = &card.state {
                let padding = PADDING.map(|side| px(side * zoom as f32));
                view.update(cx, |view, cx| view.set_zoom(text_zoom(zoom), padding, cx));
            }
        }
        self.let_go();
        waits
    }

    fn start(&self, node: Node, note: Option<VaultPath>, cx: &mut Context<Self>) -> Card {
        let last_shown = self.now;
        let card = |state, modified| Card {
            content: node.content.clone(),
            state,
            modified,
            last_shown,
        };
        let (path, subpath) = match (&node.content, note) {
            (Content::File { subpath, .. }, Some(path)) => (path, subpath.clone()),
            (Content::Text(text), _) if !text.trim().is_empty() => {
                let text = NoteText {
                    path: self.path(cx).clone(),
                    text: text.clone(),
                };
                return card(State::Read(text), None);
            }
            _ => return card(State::Empty, None),
        };
        let modified = self.modified(&path, cx);
        if modified.is_none() {
            return card(State::Missing, None);
        }
        let subpath = subpath.as_deref().map(subpath_of);
        let read = NoteText::load_section(path, subpath, &self.vault, cx);
        let id = node.id.clone();
        let task = cx.spawn(async move |this, cx| {
            let note = read.await;
            this.update(cx, |this, cx| {
                if let Some(card) = this.cards.get_mut(&id) {
                    card.state = match note {
                        None => State::Missing,
                        Some(note) if note.is_empty() => State::Empty,
                        Some(note) => State::Read(note),
                    };
                    cx.notify();
                }
            })
            .ok();
        });
        card(State::Reading { _task: task }, modified)
    }

    pub(super) fn modified(&self, path: &VaultPath, cx: &App) -> Option<SystemTime> {
        let files = self.vault.read(cx).files();
        Some(files.entry(path)?.stamp()?.modified)
    }

    /// Reads notes again that changed.
    pub(super) fn follow_files(&mut self, cx: &mut Context<Self>) {
        let mut stale = Vec::new();
        for (id, card) in &self.cards {
            if let Content::File { path, .. } = &card.content
                && let Ok(path) = VaultPath::parse(path)
                && self.modified(&path, cx) != card.modified
            {
                stale.push(id.clone());
            }
        }
        for id in stale {
            self.cards.remove(&id);
        }
        // Pictures and the files of other cards can have come or gone too.
        cx.notify();
    }

    fn let_go(&mut self) {
        if self.cards.len() <= MOST_KEPT {
            return;
        }
        let mut old: Vec<_> = self.cards.iter().collect();
        old.retain(|(_, card)| card.last_shown < self.now);
        old.sort_unstable_by_key(|(_, card)| card.last_shown);
        let excess = self.cards.len() - MOST_KEPT;
        let old: Vec<_> = old
            .into_iter()
            .take(excess)
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            self.cards.remove(&id);
        }
    }

    pub(super) fn inside(&self, node: &Node, cx: &App) -> Inside {
        let words = |icon, words: &str| Inside::Words(icon, words.to_owned().into());
        if let Some(card) = self.cards.get(&node.id) {
            return match &card.state {
                State::Shown { view, .. } => Inside::Text(view.clone()),
                State::Reading { .. } | State::Read(_) => Inside::Nothing,
                State::Empty => match &node.content {
                    Content::File { .. } => words(None, tr!("This note is empty").as_str()),
                    _ => Inside::Nothing,
                },
                State::Missing => words(
                    Some(IconName::File),
                    tr!("Not found in this vault").as_str(),
                ),
            };
        }
        match &node.content {
            Content::File { path, .. } => {
                let file = VaultPath::parse(path).ok();
                let is_there = file.is_some_and(|file| self.modified(&file, cx).is_some());
                match is_there {
                    true => Inside::Words(Some(IconName::File), name_of(node)),
                    false => words(
                        Some(IconName::File),
                        tr!("Not found in this vault").as_str(),
                    ),
                }
            }
            Content::Link(address) => words(Some(IconName::ExternalLink), address),
            Content::Unknown(_) => Inside::Words(None, name_of(node)),
            Content::Text(_) | Content::Group { .. } => Inside::Nothing,
        }
    }
}

/// Room for the text of a card at a zoom.
pub(super) fn shows_text(zoom: f64) -> bool {
    zoom * f64::from(TEXT_SIZE) >= 6.
}

pub(super) fn label_size(zoom: f64) -> Pixels {
    px((zoom as f32 * 13.).clamp(10., 18.))
}
