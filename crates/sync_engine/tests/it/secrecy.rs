use std::{fs, sync::Mutex};

use log::{LevelFilter, Log, Metadata, Record};
use serde_json::Value;
use sync_test_server::Faults;

use crate::world::{PASSWORD, World, session};

static LOGGED: Mutex<String> = Mutex::new(String::new());

struct Capture;

impl Log for Capture {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        *LOGGED.lock().unwrap() += &format!("{} {}\n", record.target(), record.args());
    }

    fn flush(&self) {}
}

/// The other tests of this program log too, which only adds to what is checked.
#[test]
fn neither_logs_nor_the_state_hold_a_secret() {
    if log::set_logger(&Capture).is_err() {
        return;
    }
    log::set_max_level(LevelFilter::Trace);
    let world = World::new();
    let mut devices = [world.device(0), world.device(1)];
    world.server.set_faults(Faults {
        refuse: 100,
        busy: 50,
        cut: 100,
        seed: 1,
        ..Faults::default()
    });
    let text = "a private sentence";
    devices[0].write("note.md", text);
    devices[1].write("note.md", "another private sentence");
    for _ in 0..60 {
        world.wait(10);
        devices.iter_mut().for_each(|device| _ = device.tick());
    }
    world.server.set_faults(Faults::default());
    world.settle(&mut devices);
    let conflicts = devices.iter_mut().map(|device| device.engine().conflicts());
    assert_eq!(conflicts.map(|notes| notes.len()).sum::<usize>(), 1);

    let mut shown = LOGGED.lock().unwrap().clone();
    assert!(shown.contains("sync was interrupted"));
    for device in &mut devices {
        for activity in device.engine().activities(1000).unwrap() {
            shown += &format!("{activity}\n{activity:?}\n");
        }
        shown += &format!("{:?}", device.engine().status());
        for suffix in ["", "-wal"] {
            let state = device.root().join(format!(".pitaya/sync.db{suffix}"));
            shown += &String::from_utf8_lossy(&fs::read(state).unwrap());
        }
    }
    let mut secrets = vec![
        text.to_owned(),
        "another private".to_owned(),
        PASSWORD.to_owned(),
    ];
    for number in 0..2 {
        let stored: Value = serde_json::from_slice(&session(number)).unwrap();
        for name in ["access_token", "refresh_token", "identity_key"] {
            secrets.push(stored["session"][name].as_str().unwrap().to_owned());
        }
    }
    secrets.extend(["access-token-signature", "refresh-token-"].map(str::to_owned));
    for secret in secrets {
        assert!(!shown.contains(&secret), "a secret is shown");
    }
    assert!(!world.server.has_seen("private sentence"));
}
