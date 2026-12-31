use std::fs;

use anyhow::{Context, Result, ensure};
use memory::{
    Access, AgentId, Grant, Mode, Reach,
    recall::{Budget, Recall, Request},
};
use tempfile::TempDir;
use vault::{Vault, VaultPath};

use super::{Passage, Reply, Strategy};
use crate::{score::BUDGETS, vault::Note};

/// The memory of Pitaya, asked with the question as it is.
pub struct MemoryRecall {
    recall: Recall,
    access: Access,
    _folder: TempDir,
}

impl MemoryRecall {
    pub fn new(notes: &[Note]) -> Result<Self> {
        let folder = tempfile::tempdir()?;
        for note in notes {
            let path = folder.path().join(&note.path);
            fs::create_dir_all(path.parent().context("a note is in a folder")?)?;
            fs::write(path, &note.source)?;
        }
        let (vault, _) = Vault::open(folder.path())?;
        let readable = vec![VaultPath::parse("Notes")?, VaultPath::parse("Journal")?];
        let grant = Grant::new(Mode::Read, Reach::These(readable));
        let access = Access::new(AgentId::parse("bench")?, VaultPath::parse("Memory")?, grant);
        Ok(Self {
            recall: Recall::new(vault),
            access: access.context("agents may read these folders")?,
            _folder: folder,
        })
    }
}

impl Strategy for MemoryRecall {
    fn name(&self) -> &'static str {
        "memory recall"
    }

    fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>> {
        let budget = Budget::new(budget).context("the budget is too small")?;
        let request = Request::new(question, budget);
        let answer = self.recall.recall(&self.access, &request)?;
        ensure!(
            answer.tokens <= budget.tokens(),
            "{} tokens for a budget of {}",
            answer.tokens,
            budget.tokens()
        );
        let mut end = 0;
        let mut passages = Vec::new();
        for passage in answer.passages {
            let found = answer.text[end..].find(&passage.text).with_context(|| {
                format!("the answer does not show the passage of {}", passage.path)
            })?;
            let start = end + found;
            end = start + passage.text.len();
            let last = passage.line + passage.text.lines().count().saturating_sub(1);
            passages.push(Passage {
                path: passage.path.to_string(),
                lines: passage.line..=last,
                shown: start..end,
            });
        }
        Ok(vec![Reply {
            request: format!("recall {question} {}", budget.tokens()),
            text: answer.text,
            passages,
        }])
    }

    /// A larger budget sends the first passages again, so every call is paid in full.
    fn keep_asking(&mut self, question: &str) -> Result<Vec<Reply>> {
        let calls = BUDGETS.map(|budget| self.ask(question, budget));
        Ok(calls.into_iter().collect::<Result<Vec<_>>>()?.concat())
    }
}
