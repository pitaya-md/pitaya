//! The providers of language models that Pitaya can use, one file for each. How a person signs in is a
//! [`Credential`], apart from the provider, so that the same provider works with an account or a key.

mod anthropic;
mod chat_gpt;
mod credential;
mod events;
mod id_token;
mod open_ai;
mod sign_in;
mod web;

pub use anthropic::Anthropic;
pub use chat_gpt::{Account, ChatGpt, SignOutError};
pub use credential::{ApiKey, Credential, CredentialError, KeptKey};
pub use open_ai::OpenAi;
pub use sign_in::{SignIn, SignInError, Who};

language::translations!();
