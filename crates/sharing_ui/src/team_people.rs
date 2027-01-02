use std::sync::Arc;

use gpui::{App, Div, Image, IntoElement, ParentElement, SharedString, Styled, Window, div, px};
use language::tr;
use rustc_hash::FxHashMap;
use sync::{
    TeamId, UserId,
    wire::{Team, TeamMember},
};
use sync_client::{Client, Error, Result};
use sync_ui::{
    ChoiceRow,
    dialog::{note, part_title, rows},
    form::face,
};
use ui::rems_from_px;

const FACE: f32 = 24.;

/// The team that a vault belongs to, whose people an invitation suggests.
pub(crate) struct TeamPeople {
    team: Team,
    members: Vec<TeamMember>,
    photos: FxHashMap<String, Arc<Image>>,
}

impl TeamPeople {
    /// Nothing when the person is in the vault but not in its team.
    pub fn read(client: &Client, id: &TeamId) -> Result<Option<Self>> {
        let mut teams = client.teams()?.items.into_iter();
        let Some(team) = teams.find(|team| team.id == *id) else {
            return Ok(None);
        };
        let members = match client.team_members(id) {
            Err(Error::NotFound) => return Ok(None),
            members => members?.items,
        };
        Ok(Some(Self {
            team,
            members,
            photos: FxHashMap::default(),
        }))
    }

    pub fn photo_paths(&self) -> Vec<String> {
        let photos = self.members.iter().map(|member| member.photo.clone());
        photos.flatten().collect()
    }

    pub fn keep_photo(&mut self, path: String, photo: Arc<Image>) {
        self.photos.insert(path, photo);
    }

    /// Someone whom the person may put in the vault without an invitation. Only those who manage the
    /// team may do that.
    pub fn may_add(&self, email: &str) -> Option<(TeamId, UserId)> {
        let mut members = self.members.iter();
        let member = members.find(|member| member.email.eq_ignore_ascii_case(email))?;
        let manages = self.team.role.is_manager();
        manages.then(|| (self.team.id.clone(), member.user_id.clone()))
    }

    /// Those whom `is_free` takes, with the ones that fit `query` or are chosen in the list. Nothing
    /// without anyone to suggest.
    pub fn list(
        &self,
        query: &str,
        chosen: &[String],
        is_free: impl Fn(&str) -> bool,
        toggle: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Option<Div> {
        let query = query.to_lowercase();
        let shows = |member: &&TeamMember| {
            let fits = [&member.display_name, &member.email]
                .iter()
                .any(|text| text.to_lowercase().contains(&query));
            is_free(&member.email) && (fits || chosen.contains(&member.email.to_lowercase()))
        };
        let people = self.members.iter().filter(shows).map(|member| {
            let email = member.email.to_lowercase();
            let name = match member.display_name.trim() {
                "" => &member.email,
                name => name,
            };
            let name = SharedString::from(name.to_owned());
            let photo = member.photo.as_ref().and_then(|path| self.photos.get(path));
            let (toggle, toggled) = (toggle.clone(), email.clone());
            ChoiceRow::new(
                format!("invite.person-{email}"),
                name.clone(),
                face(photo.cloned(), &name, px(FACE), cx),
                chosen.contains(&email),
                move |window, cx| toggle(toggled.clone(), window, cx),
            )
            .detail((*name != *member.email).then(|| member.email.clone()))
            .into_any_element()
        });
        let people: Vec<_> = people.collect();
        let at_once = self.team.role.is_manager();
        (!people.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(6.))
                .child(part_title(tr!("People of {name}", name = self.team.name)))
                .child(rows("invite.people", people, cx))
                .children(
                    at_once.then(|| note(tr!("They get in at once, without an invitation."), cx)),
                )
        })
    }
}
