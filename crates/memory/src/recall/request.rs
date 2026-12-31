use crate::{Kind, MemoryNote, Status};

/// How many tokens an answer may take, metadata included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Budget(usize);

impl Budget {
    /// Less has no room for one short passage and where it came from.
    pub const MIN: Self = Self(150);

    pub fn new(tokens: usize) -> Option<Self> {
        (tokens >= Self::MIN.0).then_some(Self(tokens))
    }

    pub fn tokens(self) -> usize {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Plain words. Nothing in it is syntax.
    pub query: String,
    /// Leaves out the memories of other projects. The ones without a project always count.
    pub project: Option<String>,
    /// Empty for every kind and for notes that are not memories.
    pub kinds: Vec<Kind>,
    pub statuses: Statuses,
    pub budget: Budget,
}

impl Request {
    pub fn new(query: impl Into<String>, budget: Budget) -> Self {
        Self {
            query: query.into(),
            project: None,
            kinds: Vec::new(),
            statuses: Statuses::Active,
            budget,
        }
    }

    pub(super) fn accepts(&self, memory: &MemoryNote) -> bool {
        let projects = self.project.as_deref().zip(memory.project.as_deref());
        self.statuses.include(memory.status)
            && (self.kinds.is_empty() || self.kinds.contains(&memory.kind))
            && projects.is_none_or(|(wanted, project)| wanted == project)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Statuses {
    #[default]
    Active,
    Superseded,
    Any,
}

impl Statuses {
    pub fn include(self, status: Status) -> bool {
        match self {
            Self::Active => status == Status::Active,
            Self::Superseded => status == Status::Superseded,
            Self::Any => true,
        }
    }
}
