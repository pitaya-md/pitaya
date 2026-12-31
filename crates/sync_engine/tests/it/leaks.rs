//! Two people who change restricted notes and open ones, in an order that a seed decides, with lost
//! connections and crashes. Nobody else may ever read a restricted text.

use std::{env, fs};

use sync_client::VaultFiles;
use sync_test_server::Faults;

use crate::{
    simulation::Dice,
    trades::{RESTRICTED_FILES, secrets, secrets_now, with_restricted_note, world},
    world::{Device, World, vault_id},
};

/// Set it to try this many seeds, or one with [`SEED`].
const SEEDS: &str = "SYNC_LEAK_SEEDS";
const SEED: &str = "SYNC_LEAK_SEED";
/// A restricted note changes and gets another name while the app is closed, and the server has its old
/// text no longer.
const TEXT_IS_GONE: u64 = 640;
const STEPS: usize = 60;
const NAMES: [&str; 5] = ["own.md", "a.md", "b.md", "open/a.md", "open/b.md"];
const INSIDE: [&str; 3] = ["note.md", "a.md", "b.md"];
const FOLDERS: [&str; 3] = ["closed", "one", "two"];

struct People {
    dice: Dice,
    world: World,
    devices: [Device; 2],
    reader: VaultFiles,
    texts: usize,
    is_offline: [bool; 2],
    /// The server forgets the restriction of a note that is deleted, until the app of somebody who
    /// manages the vault puts it back. Whoever looks before that finds the old versions.
    has_deleted: bool,
    is_shown: bool,
    told: [usize; 2],
    rules: Vec<String>,
}

impl People {
    fn show(&self, who: usize, action: &str) {
        if self.is_shown {
            eprintln!("{who} {action}");
        }
    }

    fn check(&mut self) {
        let seen = secrets_now(&self.reader);
        if self.is_shown {
            for (who, device) in self.devices.iter_mut().enumerate() {
                let Some(engine) = &device.engine else {
                    continue;
                };
                let activities = engine.activities(500).unwrap();
                for activity in activities.iter().rev().skip(self.told[who]) {
                    eprintln!("{who} -- {activity}");
                }
                self.told[who] = activities.len();
            }
            let rules = self.world.server.path_rules(&vault_id());
            let rules: Vec<_> = rules.iter().map(|rule| rule.path.clone()).collect();
            if rules != self.rules {
                eprintln!("rules {rules:?}");
                self.rules = rules;
            }
        }
        assert!(seen.is_empty(), "somebody else reads {seen:?}");
    }

    fn write(&mut self, who: usize, path: &str, text: &str) {
        self.show(who, &format!("writes {path}: {text:?}"));
        let device = &self.devices[who];
        let location = device.root().join(path);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
        let _ = device.vault().rescan();
    }

    fn is_secret(&self, who: usize, path: &str) -> bool {
        let text = fs::read_to_string(self.devices[who].root().join(path));
        text.is_ok_and(|text| text.contains("secret"))
    }

    fn rename(&mut self, who: usize, from: &str, to: &str) {
        let root = self.devices[who].root().to_owned();
        if !root.join(from).exists() || root.join(to).exists() {
            return;
        }

        // Nobody can tell several of these at once from a note that a person takes out.
        let is_followed = FOLDERS.iter().any(|folder| from.starts_with(folder));
        if is_followed {
            self.devices[who].fuse.light(0);
            self.devices[who].tick();
            if !root.join(from).exists() || root.join(to).exists() {
                return;
            }
        }
        if is_followed || self.dice.percent(70) {
            self.show(who, &format!("renames {from} to {to}"));
            self.devices[who].vault().rescan().unwrap();
            self.devices[who].rename(from, to);
            if is_followed {
                self.devices[who].tick();
            }
            return;
        }
        self.show(who, &format!("renames {from} to {to} while closed"));
        self.devices[who].close();
        fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
        fs::rename(root.join(from), root.join(to)).unwrap();
        self.devices[who].reopen();
    }

    fn step(&mut self) {
        let who = self.dice.below(2);
        let name = *self.dice.pick(&NAMES);
        match self.dice.below(100) {
            0..30 => {
                let tree: Vec<_> = self.devices[who].tree().into_iter().collect();
                if tree.is_empty() {
                    return;
                }
                let (path, text) = self.dice.pick(&tree).clone();
                self.texts += 1;
                let kind = match self.is_secret(who, &path) {
                    true => "secret words",
                    false => "public lines",
                };
                let text = format!("{text}{kind} {}\n", self.texts);
                self.write(who, &path, &text);
            }
            30..42 => {
                if !self.devices[who].root().join(name).exists() {
                    self.texts += 1;
                    let text = format!("Open\n\npublic page {}\n", self.texts);
                    self.write(who, name, &text);
                }
            }
            42..62 => {
                let from = *self.dice.pick(&NAMES);
                self.rename(who, from, name);
            }
            62..68 => {
                let folder = *self.dice.pick(&FOLDERS);
                let (from, to) = (*self.dice.pick(&INSIDE), *self.dice.pick(&INSIDE));
                self.rename(who, &format!("{folder}/{from}"), &format!("{folder}/{to}"));
            }
            68..74 => {
                let (from, to) = (*self.dice.pick(&FOLDERS), *self.dice.pick(&FOLDERS));
                self.rename(who, from, to);
            }
            74..80 => {
                if self.devices[who].root().join(name).exists() {
                    self.show(who, &format!("deletes {name}"));
                    self.has_deleted |= self.is_secret(who, name);
                    self.devices[who].vault().rescan().unwrap();
                    self.devices[who].delete(name);
                }
            }
            80..92 => {
                self.is_offline[who] = !self.is_offline[who];
                self.show(who, &format!("offline: {}", self.is_offline[who]));
                let id = self.devices[who].client.device_id().unwrap();
                self.world
                    .server
                    .set_offline(id.as_str(), self.is_offline[who]);
            }
            92..96 => {
                let steps = i64::try_from(self.dice.below(60)).unwrap() + 1;
                self.show(who, &format!("crashes in {steps} steps"));
                self.devices[who].fuse.light(steps);
            }
            _ => {
                self.show(who, "restarts");
                self.devices[who].restart();
            }
        }
        for _ in 0..self.dice.below(5) {
            let who = self.dice.below(2);
            self.show(who, "ticks");
            self.devices[who].tick();
            self.check();
        }
        let seconds = [0, 1, 5, 40, 700][self.dice.below(5)];
        self.world.wait(seconds);
    }
}

fn simulate(seed: u64, is_shown: bool) {
    let world = world();
    let (devices, reader) = with_restricted_note(&world);
    let mut people = People {
        dice: Dice(seed),
        world,
        devices,
        reader,
        texts: 0,
        is_offline: [false; 2],
        has_deleted: false,
        is_shown,
        told: [0; 2],
        rules: Vec::new(),
    };
    for path in RESTRICTED_FILES {
        people.write(0, path, "a secret start\n");
    }
    people.world.settle(&mut people.devices);
    for _ in 0..STEPS {
        people.step();
    }
    people.world.server.set_faults(Faults::default());
    for device in &mut people.devices {
        device.fuse.light(0);
        let id = device.client.device_id().unwrap();
        people.world.server.set_offline(id.as_str(), false);
        device.vault().rescan().unwrap();
    }
    for _ in 0..3 {
        people.world.settle(&mut people.devices);
        people.check();
        people.world.wait(700);
    }
    let seen = secrets(&people.reader);
    assert!(
        people.has_deleted || seen.is_empty(),
        "somebody else reads the versions {seen:?}"
    );
}

#[test]
fn nobody_else_reads_a_restricted_text() {
    if let Ok(seed) = env::var(SEED) {
        let _ = log::set_logger(&crate::simulation::Printer)
            .map(|()| log::set_max_level(log::LevelFilter::Trace));
        return simulate(seed.parse().unwrap(), true);
    }
    let seeds = env::var(SEEDS).map_or(6, |seeds| seeds.parse().unwrap());
    let failed: Vec<_> = (0..seeds)
        .chain([TEXT_IS_GONE])
        .filter(|&seed| std::panic::catch_unwind(|| simulate(seed, false)).is_err())
        .collect();
    assert!(failed.is_empty(), "run {SEED} with {failed:?} to see it");
}
