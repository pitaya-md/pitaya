use base64ct::{Base64, Encoding};
use serde::Serialize;
use sync::wire::{
    TemplateAudience, TemplateKind, TemplateShare, TemplateStatus, parse_template_payload,
    parse_template_share, parse_template_shares,
};

use crate::{
    Error, Method, Result, VaultFiles,
    client::{Call, segment},
    compression::{compressed, decompressed},
    files::TRANSFER_TIMEOUT,
};

/// What the server takes. For the team that is the compressed and encrypted text.
const MAX_PAYLOAD: usize = 1024 * 1024;
/// A larger text than this is no template.
const MAX_CONTENT: u64 = 16 * 1024 * 1024;

/// Who can use a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateReaders<'a> {
    /// The members of the vault, or only a group of them. The content is encrypted with the key of
    /// the vault, which every member has: it is the server that keeps it from the others.
    Team { group_id: Option<&'a str> },
    /// Everyone who has the link. The content is not encrypted.
    Link,
    /// Everyone, once the server checked its form. The content is not encrypted.
    Market,
}

/// A template on its way to the server.
#[derive(Clone, Debug)]
pub struct OutgoingTemplate<'a> {
    pub kind: TemplateKind,
    /// The server can read the name and the description.
    pub name: &'a str,
    pub description: &'a str,
    pub readers: TemplateReaders<'a>,
    pub includes_samples: bool,
    pub content: &'a [u8],
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<TemplateKind>,
    audience: TemplateAudience,
    group_id: Option<&'a str>,
    name: &'a str,
    description: &'a str,
    include_samples: bool,
    #[serde(flatten)]
    payload: Payload,
}

#[derive(Serialize)]
struct Payload {
    payload: String,
    encrypted: bool,
}

/// The templates that the members of a vault share.
impl VaultFiles {
    /// The templates of the vault that the server shows to this account: those for the team, the
    /// public ones of this account, and for a manager all public ones.
    pub fn shared_templates(&self) -> Result<Vec<TemplateShare>> {
        let call = Call::new(Method::Get, self.path("/templates/"));
        let shares = parse_template_shares(&self.client.read(call)?)?;
        for rejected in shares.rejected {
            log::warn!("cannot read a shared template: {}", rejected.reason);
        }
        Ok(shares.items)
    }

    /// The templates for the team that the server gives to this account, its own ones included.
    pub fn team_templates(&self) -> Result<Vec<TemplateShare>> {
        let mut shares = self.shared_templates()?;
        shares.retain(|share| !share.is_public() && share.status == TemplateStatus::Published);
        Ok(shares)
    }

    pub fn template_content(&self, id: &str) -> Result<Vec<u8>> {
        let call = Call::new(Method::Get, self.template_payload(id)).timeout(TRANSFER_TIMEOUT);
        let payload = parse_template_payload(&self.client.read(call)?)?;
        if !payload.is_encrypted {
            return Err(sync::CryptoError::Rejected.into());
        }
        decompressed(&self.key.open(&payload.content)?, MAX_CONTENT)
    }

    pub fn share_template(&self, template: &OutgoingTemplate) -> Result<TemplateShare> {
        let body = Body {
            kind: Some(template.kind),
            ..self.template_body(template)?
        };
        let call = Call::new(Method::Post, self.path("/templates/")).timeout(TRANSFER_TIMEOUT);
        Ok(parse_template_share(&self.client.read(call.json(&body))?)?)
    }

    /// Changes everything about a shared template but its kind. It keeps its link.
    pub fn change_shared_template(
        &self,
        id: &str,
        template: &OutgoingTemplate,
    ) -> Result<TemplateShare> {
        let call = Call::new(Method::Patch, self.template(id))
            .repeatable()
            .timeout(TRANSFER_TIMEOUT)
            .json(&self.template_body(template)?);
        Ok(parse_template_share(&self.client.read(call)?)?)
    }

    /// Replaces the content of a template that the team has. It fails with [`Error::NotFound`] when
    /// someone stopped sharing it meanwhile, or when it is now for others than `group_id`, which
    /// happens when a group is deleted.
    pub fn update_shared_template(
        &self,
        id: &str,
        kind: TemplateKind,
        group_id: Option<&str>,
        content: &[u8],
    ) -> Result<TemplateShare> {
        let shares = self.team_templates()?;
        let is_same = |share: &TemplateShare| {
            share.id == id && share.kind == kind && share.group_id.as_deref() == group_id
        };
        if !shares.iter().any(is_same) {
            return Err(Error::NotFound);
        }
        let call = Call::new(Method::Put, self.template_payload(id))
            .repeatable()
            .timeout(TRANSFER_TIMEOUT)
            .json(&self.sealed(content)?);
        Ok(parse_template_share(&self.client.read(call)?)?)
    }

    /// Nobody gets the template from the server any more. Copies that people made stay.
    pub fn stop_sharing_template(&self, id: &str) -> Result<()> {
        let call = Call::new(Method::Delete, self.template(id)).repeatable();
        match self.client.run(call) {
            Err(Error::NotFound) => Ok(()),
            done => done,
        }
    }

    /// The templates that the server gives only to this group. A server without templates has none.
    pub fn templates_of_group(&self, group: &str) -> Result<Vec<TemplateShare>> {
        let mut templates = match self.team_templates() {
            Err(error) if error.is_unknown_request() => Vec::new(),
            templates => templates?,
        };
        templates.retain(|share| share.group_id.as_deref() == Some(group));
        Ok(templates)
    }

    /// Stops sharing the templates of the group, then deletes it. The server would give them to
    /// everyone in the vault without the group. When one cannot be stopped, the group stays.
    pub fn delete_group(&self, group: &str) -> Result<()> {
        for template in self.templates_of_group(group)? {
            self.stop_sharing_template(&template.id)?;
        }
        self.client.delete_group(self.vault(), group)
    }

    fn template_body<'a>(&self, template: &OutgoingTemplate<'a>) -> Result<Body<'a>> {
        let (audience, group_id, payload) = match template.readers {
            TemplateReaders::Team { group_id } => (
                TemplateAudience::Team,
                group_id,
                self.sealed(template.content)?,
            ),
            TemplateReaders::Link => (TemplateAudience::Link, None, open(template.content)?),
            TemplateReaders::Market => (TemplateAudience::Market, None, open(template.content)?),
        };
        Ok(Body {
            kind: None,
            audience,
            group_id,
            name: template.name,
            description: template.description,
            include_samples: template.includes_samples,
            payload,
        })
    }

    fn sealed(&self, content: &[u8]) -> Result<Payload> {
        Ok(Payload {
            payload: Base64::encode_string(&self.key.seal(&compressed(content))?),
            encrypted: true,
        })
    }

    fn template(&self, id: &str) -> String {
        self.path(&format!("/templates/{}", segment(id)))
    }

    fn template_payload(&self, id: &str) -> String {
        format!("{}/payload", self.template(id))
    }
}

fn open(content: &[u8]) -> Result<Payload> {
    if content.len() > MAX_PAYLOAD {
        return Err(Error::TooLarge);
    }
    Ok(Payload {
        payload: Base64::encode_string(content),
        encrypted: false,
    })
}
