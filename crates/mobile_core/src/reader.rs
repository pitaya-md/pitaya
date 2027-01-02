use std::sync::Arc;

use jiff::tz::TimeZone;
use markdown::Date;
use properties::{
    Authors, Collation, Device, Person, PropertyTypes, VaultSchema, database::Environment,
};
use serde::Deserialize;

use crate::{
    CoreError,
    error::{failed, refused},
};

/// What the phone knows and the files do not.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reader {
    /// The day on the clock of the phone.
    today: String,
    /// Such as `America/Sao_Paulo`.
    time_zone: String,
    /// Such as `pt-BR`.
    locale: String,
    user: Option<String>,
    device: String,
    members: Vec<Named>,
    devices: Vec<Named>,
}

#[derive(Deserialize)]
pub(crate) struct Named {
    id: String,
    label: String,
}

impl Reader {
    /// For questions whose answer is the same for everyone.
    pub(crate) fn nobody() -> Self {
        Self {
            today: "1970-01-01".to_owned(),
            time_zone: "UTC".to_owned(),
            locale: "und".to_owned(),
            user: None,
            device: String::new(),
            members: Vec::new(),
            devices: Vec::new(),
        }
    }

    pub(crate) fn authors(&self) -> Authors {
        let device = |named: &Named| Device {
            id: named.id.clone(),
            label: named.label.clone(),
        };
        let person = |named: &Named| Person {
            id: named.id.clone(),
            label: named.label.clone(),
            email: None,
            avatar_url: None,
        };
        Authors {
            user: self.user.clone(),
            members: self.members.iter().map(person).collect(),
            device: self.device.clone(),
            devices: self.devices.iter().map(device).collect(),
        }
    }

    pub(crate) fn collation(&self) -> Result<Collation, CoreError> {
        let collation = Collation::new(&self.locale).or_else(|_| Collation::new("und"));
        collation.map_err(failed)
    }

    pub(crate) fn time_zone(&self) -> TimeZone {
        TimeZone::get(&self.time_zone).unwrap_or_else(|_| TimeZone::system())
    }

    pub(crate) fn environment(
        &self,
        schema: VaultSchema,
        types: PropertyTypes,
    ) -> Result<Environment, CoreError> {
        let today = Date::parse(&self.today).ok_or_else(|| refused("the day is not a date"))?;
        Ok(Environment {
            schema: schema.into(),
            types: types.into(),
            collation: Arc::new(self.collation()?),
            current_user: self.authors().current(),
            today,
            time_zone: self.time_zone(),
        })
    }
}
