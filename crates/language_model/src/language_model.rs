//! What Pitaya asks of a language model, whoever runs it. It knows no network, no account and no
//! vault: `language_models` has the providers, and whoever asks answers the calls of tools.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A company or program that runs models.
pub trait Provider: Send + Sync {
    /// The same in every version, because it is written into conversations.
    fn id(&self) -> &'static str;

    /// Who gets what is asked, for the person.
    fn company(&self) -> &'static str;

    /// The models that this account may use, the best choice first. Blocks.
    fn models(&self) -> Result<Vec<Model>, ModelError>;

    /// Blocks until the model begins to answer, and then at each step. Dropping the answer ends it.
    fn ask(&self, request: &Request) -> Result<Answer, ModelError>;
}

/// Ends with [`Event::Finished`], or with an error. An answer that just stops is an error too.
pub type Answer = Box<dyn Iterator<Item = Result<Event, ModelError>> + Send>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    /// For the person.
    pub name: String,
}

/// All that the model gets. Providers keep nothing between two requests.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub model: String,
    pub instructions: String,
    pub items: Vec<Item>,
    /// The same tools in the same order for the whole conversation, so that the provider can keep its
    /// start.
    pub tools: Vec<Tool>,
    /// The same for the whole conversation, for the same reason. It says nothing about the person.
    pub conversation: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// The JSON Schema of the arguments.
    pub schema: Value,
}

/// One step of a conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Person(String),
    Model(Output),
    /// What a tool returned, or why it did not work. It follows its call.
    Result {
        call: String,
        text: String,
        worked: bool,
    },
}

/// One thing that the model made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub content: Content,
    /// As the provider wrote it. Models answer better when they get this back in the same turn, and
    /// another provider can still use the content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Original>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    /// In Markdown.
    Text(String),
    Call(Call),
    /// Only the provider can read it.
    Thought,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Original {
    /// The [`Provider::id`].
    pub provider: String,
    pub value: Value,
}

/// The model wants a tool. It gets the answer as an [`Item::Result`] in the next request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub id: String,
    pub tool: String,
    pub arguments: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The next piece of a text, to show at once. [`Event::Output`] has the whole text again and ends
    /// it, so a piece that comes later belongs to another one.
    Text(String),
    /// Goes into the next request, in the order in which it came.
    Output(Output),
    Finished(Usage),
}

/// The tokens of one request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    /// The part of the input that the provider had kept.
    pub kept: u64,
    pub output: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    #[error("sign in again, because {0} did not accept the account")]
    SignedOut(&'static str),
    #[error("{0} did not accept the key. Remove it and use another one")]
    KeyRefused(&'static str),
    #[error("the keychain of this computer did not give the account. Unlock it and try again")]
    AccountUnreadable,
    #[error("{0} does not let this account do that")]
    NotAllowed(&'static str),
    #[error("the account reached its limit at {0}")]
    LimitReached(&'static str),
    #[error("{0} is busy. Try again in a moment")]
    Busy(&'static str),
    #[error("the conversation is too long for this model")]
    TooLong,
    /// What the person saw of the answer does not count.
    #[error("{0} did not let the model answer this. Ask in another way, or choose another model")]
    Declined(&'static str),
    #[error("the model stopped before the end of its answer")]
    Unfinished,
    #[error("{company} cannot be reached: {reason}")]
    Unreachable {
        company: &'static str,
        reason: String,
    },
    /// In the words of the provider.
    #[error("{company}: {reason}")]
    Refused {
        company: &'static str,
        reason: String,
    },
}

impl ModelError {
    /// Whether the same request can work a little later, so that it is worth asking again before
    /// anything was shown.
    pub fn is_temporary(&self) -> bool {
        matches!(self, Self::Busy(_) | Self::Unreachable { .. })
    }
}
