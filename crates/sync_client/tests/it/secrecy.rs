use std::sync::{Arc, Mutex};

use log::{Level, LevelFilter, Log, Metadata, Record};
use sync_client::HttpTransport;
use sync_test_server::Faults;

use crate::setup::{EMAIL, PASSWORD, Setup, connected, new_files, password};

static LOGGED: Mutex<String> = Mutex::new(String::new());

struct Capture;

impl Log for Capture {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let mut logged = LOGGED.lock().unwrap();
        logged.push_str(&format!("{} {}\n", record.target(), record.args()));
    }

    fn flush(&self) {}
}

#[test]
fn no_secret_reaches_a_log_or_an_error() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let setup = Setup::new();
    let socket = setup.server.listen().unwrap();
    let connection = Arc::new(HttpTransport::new("test"));
    let remote = connected(&socket.url, connection, setup.clock.clone());
    remote
        .register("eve@example.org", &password(PASSWORD), "Eve")
        .unwrap();
    remote.vaults().unwrap();
    let (device, signed_in) = setup.registered();
    let recovery = signed_in.recovery_key.unwrap();
    let mut shown = format!("{:?} {:?}", signed_in.account, recovery);
    let files = new_files(&device);
    let note = "note.md".parse().unwrap();

    for seed in 0..40 {
        setup.server.set_faults(Faults {
            refuse: 200,
            busy: 200,
            lose: 200,
            cut: 200,
            seed,
            ..Faults::default()
        });
        setup.server.expire_access_tokens();
        let errors = [
            device.sign_in(EMAIL, &password("a wrong password")).err(),
            device.vaults().err(),
            files.upload(&note, b"the text of the note", Some(9)).err(),
            files.download(&note, None).err(),
            device.vault_key(files.vault()).err(),
        ];
        for error in errors.into_iter().flatten() {
            shown.push_str(&format!("{error} {error:?}\n"));
        }
        setup.server.set_faults(Faults::default());
        if device.account().unwrap().is_none() {
            device.sign_in(EMAIL, &password(PASSWORD)).unwrap();
        }
    }
    setup.server.revoke_sessions();
    shown.push_str(&format!("{:?}", device.vaults().unwrap_err()));
    log::log!(Level::Info, "the capture works");

    shown.push_str(&LOGGED.lock().unwrap());
    assert!(shown.contains("the capture works"));
    let printed = recovery.to_printable();
    for secret in [
        PASSWORD,
        "a wrong password",
        "access-token-signature",
        "refresh-token-",
        "the text of the note",
        &printed[..9],
    ] {
        assert!(!shown.contains(secret), "{secret:?} is shown in {shown}");
    }
}
