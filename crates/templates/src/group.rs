use language::tr;

use crate::{Origin, Template};

const MOST_RECENT: usize = 2;

/// Templates under one label in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateGroup<'a> {
    pub kind: GroupKind,
    pub label: String,
    pub templates: Vec<&'a Template>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Recent,
    Vault,
    Team,
}

/// Groups templates for a list and leaves out empty groups. The recent ones only show without a
/// query, and only when the list has room for them.
pub fn group_templates<'a>(
    templates: &'a [Template],
    query: &str,
    with_recent: bool,
    with_team: bool,
) -> Vec<TemplateGroup<'a>> {
    let is_team = |template: &Template| template.source == Some(Origin::Team);
    let query = query.trim().to_lowercase();
    let visible = templates.iter().filter(|template| {
        (with_team || !is_team(template)) && template.name.to_lowercase().contains(&query)
    });
    let visible: Vec<_> = visible.collect();
    let mut recent = Vec::new();
    if with_recent && query.is_empty() {
        recent = visible.clone();
        recent.retain(|template| {
            template
                .last_used_at
                .as_ref()
                .is_some_and(|time| !time.is_empty())
        });
        recent.sort_by(|left, right| right.last_used_at.cmp(&left.last_used_at));
        recent.truncate(MOST_RECENT);
    }
    let rest = visible
        .into_iter()
        .filter(|template| recent.iter().all(|recent| recent.id != template.id));
    let (team, vault) = rest.partition(|template| is_team(template));
    let team_name = templates
        .iter()
        .find(|template| is_team(template))
        .and_then(|template| template.remote.as_ref()?.group.as_deref())
        .filter(|group| !group.is_empty());
    let vault_label = if with_recent {
        tr!("Your templates")
    } else {
        tr!("In this vault")
    };
    let groups = [
        (GroupKind::Recent, tr!("Recent").to_string(), recent),
        (GroupKind::Vault, vault_label.to_string(), vault),
        (
            GroupKind::Team,
            team_name.map_or_else(
                || tr!("From your team").to_string(),
                |team| tr!("From {team}"),
            ),
            team,
        ),
    ];
    groups
        .into_iter()
        .filter(|(_, _, templates)| !templates.is_empty())
        .map(|(kind, label, templates)| TemplateGroup {
            kind,
            label,
            templates,
        })
        .collect()
}
