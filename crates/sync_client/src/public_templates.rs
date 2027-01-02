use language::tr;
use std::{fmt, str::FromStr};

use sync::wire::{
    PublicTemplate, TemplateKind, TemplateShare, parse_public_template, parse_public_templates,
};
use thiserror::Error;

use crate::{
    Client, Method, Result,
    client::{Call, segment, with_query},
    files::TRANSFER_TIMEOUT,
};

/// The server takes a content of 1 MiB, which base64 makes longer.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;

/// What the link of a public template has: 4 to 64 letters, digits, `_` and `-`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TemplateSlug(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("this is not the link of a template"))]
pub struct InvalidTemplateSlug;

impl TemplateSlug {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for TemplateSlug {
    type Err = InvalidTemplateSlug;

    fn from_str(text: &str) -> Result<Self, InvalidTemplateSlug> {
        let is_kept = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        match (4..=64).contains(&text.len()) && text.bytes().all(is_kept) {
            true => Ok(Self(text.to_owned())),
            false => Err(InvalidTemplateSlug),
        }
    }
}

impl fmt::Display for TemplateSlug {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Templates that everyone can use. They need no account.
impl Client {
    /// The address that opens a public template in the app. Nothing for one of the team.
    pub fn template_link(&self, share: &TemplateShare) -> Option<String> {
        let is_open = share.is_public() && !share.slug.is_empty();
        is_open.then(|| {
            let page = format!("pitaya://t/{}", segment(&share.slug));
            with_query(&page, [("server", Some(self.server().to_string()))])
        })
    }

    /// The newest templates of the marketplace whose name or description has `query`.
    pub fn public_templates(
        &self,
        kind: Option<TemplateKind>,
        query: &str,
    ) -> Result<Vec<PublicTemplate>> {
        let kind = kind.map(|kind| match kind {
            TemplateKind::Note => "note".to_owned(),
            TemplateKind::Database => "database".to_owned(),
        });
        let query = Some(query.trim().to_owned()).filter(|query| !query.is_empty());
        let path = with_query("/template/v1/market", [("kind", kind), ("q", query)]);
        let call = Call::new(Method::Get, path).anonymous();
        let templates = parse_public_templates(&self.read_within(MAX_ANSWER, call)?)?;
        for rejected in templates.rejected {
            log::warn!("cannot read a public template: {}", rejected.reason);
        }
        let has_link = |template: &PublicTemplate| template.slug.parse::<TemplateSlug>().is_ok();
        Ok(templates.items.into_iter().filter(has_link).collect())
    }

    /// A template of the marketplace or of a link, with its content. A stranger wrote both.
    pub fn public_template(&self, slug: &TemplateSlug) -> Result<(PublicTemplate, Vec<u8>)> {
        let call = Call::new(Method::Get, format!("/template/v1/{slug}"))
            .anonymous()
            .timeout(TRANSFER_TIMEOUT);
        Ok(parse_public_template(&self.read_within(MAX_ANSWER, call)?)?)
    }
}
