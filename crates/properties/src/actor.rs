const DEVICE_PREFIX: &str = "device:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub label: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub label: String,
}

/// Everyone who can be the author of a note in this vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Authors {
    /// The member who is signed in. A vault that does not sync has none.
    pub user: Option<String>,
    pub members: Vec<Person>,
    pub device: String,
    pub devices: Vec<Device>,
}

/// Who a person, `created_by` or `last_edited_by` value stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor<'a> {
    Person {
        person: &'a Person,
        is_current: bool,
    },
    Device {
        /// Absent for a device that the vault does not know.
        label: Option<&'a str>,
        is_current: bool,
    },
    Unknown,
}

impl Authors {
    /// The value that this device writes as the author, once it is known.
    pub fn current(&self) -> Option<String> {
        let device = || format!("{DEVICE_PREFIX}{}", self.device);
        let user = self.user.clone();
        user.or_else(|| (!self.device.is_empty()).then(device))
    }

    pub fn resolve(&self, value: &str) -> Actor<'_> {
        if let Some(person) = self.members.iter().find(|member| member.id == value) {
            return Actor::Person {
                person,
                is_current: self.user.as_ref() == Some(&person.id),
            };
        }
        let id = value.strip_prefix(DEVICE_PREFIX);
        let device = id.unwrap_or(value);
        let known = self.devices.iter().find(|known| known.id == device);
        if known.is_none() && id.is_none() {
            return Actor::Unknown;
        }
        Actor::Device {
            label: known.map(|known| known.label.as_str()),
            is_current: device == self.device,
        }
    }
}
