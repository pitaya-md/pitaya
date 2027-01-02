use agent::{ASK_FOR_FOLDER, Attached};
use language::tr;
use language_model::{Call, Content, Item};
use vault::VaultPath;

use crate::chat::Live;

/// One thing that the panel shows of a conversation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Person {
        text: String,
        notes: Vec<VaultPath>,
    },
    Pip(String),
    /// Everything that Pip did between two texts.
    Work(Work),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    /// The notes that it opened, each one once.
    pub read: Vec<VaultPath>,
    pub is_searching: bool,
    pub memories: usize,
    pub suggested: Vec<VaultPath>,
    pub failed: usize,
    /// Something runs now.
    pub is_running: bool,
}

impl Work {
    fn add(&mut self, call: &Call, worked: Option<bool>) {
        self.is_running |= worked.is_none();
        if worked == Some(false) {
            self.failed += 1;
            return;
        }
        let path = call.arguments.get("path").and_then(|path| path.as_str());
        let path = path.and_then(|path| VaultPath::parse(path).ok());
        let add = |list: &mut Vec<VaultPath>| {
            if let Some(path) = path
                && !list.contains(&path)
            {
                list.push(path);
            }
        };
        match call.tool.as_str() {
            "read" => add(&mut self.read),
            "recall" => self.is_searching = true,
            "suggest" | "suggest_note" => add(&mut self.suggested),
            _ => self.memories += 1,
        }
    }

    /// In a few words.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.is_searching {
            parts.push(tr!("searched your memories").to_string());
        }
        let count = self.read.len();
        if count > 0 {
            parts.push(tr!(count, one: "read {count} note", other: "read {count} notes"));
        }
        let count = self.memories;
        if count > 0 {
            parts
                .push(tr!(count, one: "changed {count} memory", other: "changed {count} memories"));
        }
        let count = self.suggested.len();
        if count > 0 {
            parts.push(
                tr!(count, one: "suggested {count} change", other: "suggested {count} changes"),
            );
        }
        let count = self.failed;
        if count > 0 {
            parts.push(
                tr!(count, one: "{count} step did not work", other: "{count} steps did not work"),
            );
        }
        let text = parts.join(", ");
        let mut letters = text.chars();
        let start = letters.next().into_iter().flat_map(char::to_uppercase);
        start.chain(letters).collect()
    }
}

fn work(steps: &mut Vec<Step>) -> &mut Work {
    if !matches!(steps.last(), Some(Step::Work(_))) {
        steps.push(Step::Work(Work::default()));
    }
    match steps.last_mut() {
        Some(Step::Work(work)) => work,
        _ => unreachable!("the last step is work"),
    }
}

pub(crate) fn steps(items: &[Item], attached: &[Attached], live: &[Live]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut questions = 0;
    for item in items {
        match item {
            Item::Person(text) => {
                let notes = attached.iter().filter(|note| note.question == questions);
                steps.push(Step::Person {
                    text: text.clone(),
                    notes: notes.map(|attached| attached.note.clone()).collect(),
                });
                questions += 1;
            }
            Item::Model(output) => match &output.content {
                Content::Text(text) if text.trim().is_empty() => {}
                Content::Text(text) => steps.push(Step::Pip(text.clone())),
                Content::Call(call) if call.tool == ASK_FOR_FOLDER => {}
                Content::Call(call) => {
                    let worked = items.iter().find_map(|item| match item {
                        Item::Result {
                            call: id, worked, ..
                        } if *id == call.id => Some(*worked),
                        _ => None,
                    });
                    work(&mut steps).add(call, worked.or(Some(false)));
                }
                Content::Thought => {}
            },
            Item::Result { .. } => {}
        }
    }
    for live in live {
        match live {
            Live::Text(text) => steps.push(Step::Pip(text.clone())),
            Live::Call { call, worked } => work(&mut steps).add(call, *worked),
        }
    }
    steps
}
