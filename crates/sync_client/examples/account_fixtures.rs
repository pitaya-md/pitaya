//! Writes `fixtures/sync/rust-account.json`, whose keys the TypeScript tests open. Every key and
//! nonce is new on each run.

use std::{error::Error, fs, path::Path, sync::Arc};

use secrets::{MemorySecrets, Password, Secret};
use serde_json::{Value, json};
use sync::RecoveryKey;
use sync_client::{Client, ClientOptions, DeviceInfo};
use sync_test_server::{TestClock, TestServer};

fn main() -> Result<(), Box<dyn Error>> {
    let clock = Arc::new(TestClock::default());
    let server = TestServer::new(clock.clone());
    let client = Client::new(ClientOptions {
        server: "https://sync.invalid".parse()?,
        device: DeviceInfo {
            name: "Test computer".to_owned(),
            kind: "macos".to_owned(),
        },
        transport: Arc::new(server.clone()),
        secrets: Arc::new(MemorySecrets::default()),
        clock,
    });
    let first = "contraseña generated 🔋";
    let second = "другой пароль 🔋";
    let password = |text: &str| Password::new(text.to_owned());
    let sent = |target: &str| {
        server
            .requests()
            .iter()
            .rev()
            .find(|request| request.target == target)
            .and_then(|request| serde_json::from_slice::<Value>(&request.body).ok())
    };
    let printed =
        |key: &Option<RecoveryKey>| key.as_ref().map(|key| key.to_printable().to_string());

    let registered = client.register("ada@example.org", &password(first), "Ada")?;
    let recovery = registered.recovery_key;
    client.change_password(&password(first), &password(second))?;
    let token = Secret::new("ada@example.org".to_owned());
    client.reset_password(&token, &password(first), recovery.as_ref())?;
    server.add_plain_account("eve@example.org", first);
    let upgraded = client.sign_in("eve@example.org", &password(first))?;

    let fixture = json!({
        "requests": [
            {
                "password": first,
                "recoveryKey": printed(&recovery),
                "sent": sent("/auth/v1/register"),
            },
            { "password": second, "recoveryKey": null, "sent": sent("/account/v1/me/password") },
            {
                "password": first,
                "recoveryKey": printed(&recovery),
                "sent": sent("/account/v1/password/reset"),
            },
            {
                "password": first,
                "recoveryKey": printed(&upgraded.recovery_key),
                "sent": sent("/account/v1/me/keys"),
            },
        ],
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sync/rust-account.json");
    fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(&fixture)?),
    )?;
    Ok(())
}
