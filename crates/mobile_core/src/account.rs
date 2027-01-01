use sync::{
    DeviceId,
    wire::{Device, Plan},
};

use crate::{CoreError, Server};

/// What an account pays for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AccountPlan {
    Free,
    Dragon,
    Unknown,
}

/// A device that is signed in to the account.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AccountDevice {
    pub id: String,
    pub name: String,
    pub last_seen_at: Option<String>,
    pub is_revoked: bool,
    pub is_this_one: bool,
}

#[uniffi::export]
impl Server {
    /// Nothing on a server without plans.
    pub fn plan(&self) -> Result<Option<AccountPlan>, CoreError> {
        Ok(self.client.usage()?.map(|usage| usage.plan.into()))
    }

    pub fn devices(&self) -> Result<Vec<AccountDevice>, CoreError> {
        let this_one = self.client.device_id()?;
        let devices = self.client.devices()?.into_iter();
        let devices = devices.map(|device| AccountDevice::new(device, &this_one));
        Ok(devices.collect())
    }
}

impl From<Plan> for AccountPlan {
    fn from(plan: Plan) -> Self {
        match plan {
            Plan::Free => Self::Free,
            Plan::Dragon => Self::Dragon,
            Plan::Unknown => Self::Unknown,
        }
    }
}

impl AccountDevice {
    fn new(device: Device, this_one: &DeviceId) -> Self {
        Self {
            id: device.id.as_str().to_owned(),
            name: device.name,
            last_seen_at: device.last_seen_at,
            is_revoked: device.revoked,
            is_this_one: device.id == *this_one,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pretty_assertions::assert_eq;
    use sync_client::SystemClock;
    use sync_test_server::{PlanLimits, Rules, TestServer};

    use super::*;
    use crate::test_phone::signed_in;

    #[test]
    fn a_phone_reads_the_plan_and_the_devices_of_its_account() {
        let server = TestServer::new(Arc::new(SystemClock));
        let phone = signed_in(&server, "ada@example.org", true);
        assert_eq!(phone.plan().unwrap(), None);

        let other = signed_in(&server, "ada@example.org", false);
        let devices = phone.devices().unwrap();
        let here = devices.iter().filter(|device| device.is_this_one);
        let here: Vec<_> = here.map(|device| device.id.clone()).collect();
        assert_eq!(devices.len(), 2);
        assert_eq!(here, [phone.device_id().unwrap()]);
        assert_ne!(here, [other.device_id().unwrap()]);

        server.set_rules(Rules {
            plan_limits: Some(PlanLimits {
                bytes: 1000,
                vaults: 3,
                devices: 5,
            }),
            ..Rules::default()
        });
        assert_eq!(phone.plan().unwrap(), Some(AccountPlan::Free));
    }
}
