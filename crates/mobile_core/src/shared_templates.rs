use sync::wire;
use sync_client::{OutgoingTemplate, TemplateReaders, TemplateSlug};

use crate::{CoreError, Problem, Server, public_links::text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TemplateKind {
    Note,
    Database,
}

/// Who can use a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TemplateAudience {
    /// The members of the vault, or only a group of them.
    Team,
    /// Everyone with the link.
    Link,
    Market,
}

/// A template that members of a vault share.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedTemplate {
    pub id: String,
    pub kind: TemplateKind,
    pub audience: TemplateAudience,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub owner_name: String,
    pub name: String,
    pub description: String,
    /// Goes up with every new content.
    pub version: u32,
    /// Only a template for people outside of the vault has one.
    pub link: Option<String>,
    pub updated_at: String,
}

/// A template on its way to the server. Only the team gets the content encrypted.
#[derive(Clone, Debug, uniffi::Record)]
pub struct NewTemplate {
    pub kind: TemplateKind,
    pub audience: TemplateAudience,
    /// Only for the team.
    pub group_id: Option<String>,
    pub name: String,
    pub description: String,
    pub includes_samples: bool,
    pub content: String,
}

/// A template that everyone can use. A stranger wrote all of it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PublicTemplate {
    pub slug: String,
    pub kind: TemplateKind,
    pub name: String,
    pub description: String,
    pub owner_name: String,
    pub version: u32,
    pub file_count: u32,
    pub updated_at: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OpenedTemplate {
    pub template: PublicTemplate,
    pub content: String,
}

#[uniffi::export]
impl Server {
    /// The templates for the team that the server gives to this account, its own ones included.
    pub fn team_templates(&self, vault: String) -> Result<Vec<SharedTemplate>, CoreError> {
        let shares = self.files_of(vault)?.team_templates()?;
        Ok(shares.into_iter().map(|share| self.shown(share)).collect())
    }

    pub fn team_template_content(&self, vault: String, id: &str) -> Result<String, CoreError> {
        text(self.files_of(vault)?.template_content(id)?)
    }

    pub fn share_template(
        &self,
        vault: String,
        template: NewTemplate,
    ) -> Result<SharedTemplate, CoreError> {
        let share = self.files_of(vault)?.share_template(&template.outgoing())?;
        Ok(self.shown(share))
    }

    /// Changes everything about a shared template but its kind. It keeps its link.
    pub fn change_shared_template(
        &self,
        vault: String,
        id: &str,
        template: NewTemplate,
    ) -> Result<SharedTemplate, CoreError> {
        let files = self.files_of(vault)?;
        let share = files.change_shared_template(id, &template.outgoing())?;
        Ok(self.shown(share))
    }

    /// The newest templates that everyone can use.
    pub fn public_templates(&self) -> Result<Vec<PublicTemplate>, CoreError> {
        let templates = self.client.public_templates(None, "")?;
        Ok(templates.into_iter().map(Into::into).collect())
    }

    pub fn open_public_template(&self, slug: &str) -> Result<OpenedTemplate, CoreError> {
        let slug: TemplateSlug = slug
            .parse()
            .map_err(|error| CoreError::new(Problem::Other, &error))?;
        let (template, content) = self.client.public_template(&slug)?;
        Ok(OpenedTemplate {
            template: template.into(),
            content: text(content)?,
        })
    }
}

impl Server {
    fn shown(&self, share: wire::TemplateShare) -> SharedTemplate {
        SharedTemplate {
            link: self.client.template_link(&share),
            id: share.id,
            kind: share.kind.into(),
            audience: share.audience.into(),
            group_id: share.group_id,
            group_name: share.group_name,
            owner_name: share.owner_name,
            name: share.name,
            description: share.description,
            version: number(share.version),
            updated_at: share.updated_at,
        }
    }
}

impl NewTemplate {
    fn outgoing(&self) -> OutgoingTemplate<'_> {
        OutgoingTemplate {
            kind: self.kind.into(),
            name: &self.name,
            description: &self.description,
            readers: match self.audience {
                TemplateAudience::Team => TemplateReaders::Team {
                    group_id: self.group_id.as_deref(),
                },
                TemplateAudience::Link => TemplateReaders::Link,
                TemplateAudience::Market => TemplateReaders::Market,
            },
            includes_samples: self.includes_samples,
            content: self.content.as_bytes(),
        }
    }
}

fn number(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

impl From<wire::PublicTemplate> for PublicTemplate {
    fn from(template: wire::PublicTemplate) -> Self {
        Self {
            slug: template.slug,
            kind: template.kind.into(),
            name: template.name,
            description: template.description,
            owner_name: template.owner_name,
            version: number(template.version),
            file_count: number(template.file_count),
            updated_at: template.updated_at,
        }
    }
}

impl From<wire::TemplateKind> for TemplateKind {
    fn from(kind: wire::TemplateKind) -> Self {
        match kind {
            wire::TemplateKind::Note => Self::Note,
            wire::TemplateKind::Database => Self::Database,
        }
    }
}

impl From<TemplateKind> for wire::TemplateKind {
    fn from(kind: TemplateKind) -> Self {
        match kind {
            TemplateKind::Note => Self::Note,
            TemplateKind::Database => Self::Database,
        }
    }
}

impl From<wire::TemplateAudience> for TemplateAudience {
    fn from(audience: wire::TemplateAudience) -> Self {
        match audience {
            wire::TemplateAudience::Team => Self::Team,
            wire::TemplateAudience::Link => Self::Link,
            wire::TemplateAudience::Market => Self::Market,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pretty_assertions::assert_eq;
    use sync_client::SystemClock;
    use sync_test_server::TestServer;

    use super::*;
    use crate::{
        Protection,
        test_phone::{connect, signed_in},
    };

    const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";

    #[test]
    fn a_phone_shares_a_template_with_the_team_and_then_with_everyone() {
        let server = TestServer::new(Arc::new(SystemClock));
        let phone = signed_in(&server, "ada@example.org", true);
        let vault = || VAULT.to_owned();
        phone
            .create_vault(vault(), "Team", Protection::Standard)
            .unwrap();
        let template = |audience, content: &str| NewTemplate {
            kind: TemplateKind::Database,
            audience,
            group_id: None,
            name: "Books".to_owned(),
            description: "What to read".to_owned(),
            includes_samples: false,
            content: content.to_owned(),
        };
        let shared = phone
            .share_template(vault(), template(TemplateAudience::Team, "one"))
            .unwrap();
        assert_eq!(shared.link, None);
        assert_eq!(
            phone.team_templates(vault()).unwrap(),
            std::slice::from_ref(&shared)
        );
        let content = phone.team_template_content(vault(), &shared.id).unwrap();
        assert_eq!(content, "one");

        let public = phone
            .change_shared_template(vault(), &shared.id, template(TemplateAudience::Link, "two"))
            .unwrap();
        assert_eq!(public.id, shared.id);
        assert_eq!(phone.team_templates(vault()).unwrap(), []);
        let link = public.link.unwrap();
        let slug = link
            .strip_prefix("pitaya://t/")
            .and_then(|rest| rest.split_once('?'))
            .unwrap()
            .0;
        let visitor = connect(&server, &Arc::default());
        let opened = visitor.open_public_template(slug).unwrap();
        assert_eq!(
            (opened.template.name.as_str(), opened.content.as_str()),
            ("Books", "two")
        );
    }
}
