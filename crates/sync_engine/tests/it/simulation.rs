//! Several devices that write, rename, delete, lose the connection and crash, in an order that a
//! seed decides. In the end all of them must have the same files, with every word that nobody
//! removed.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fmt, fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    thread,
    time::UNIX_EPOCH,
};

use log::{LevelFilter, Log, Metadata, Record};
use sync_client::Clock;
use sync_engine::{ActivityKind, Resolution, ResolveError};
use sync_test_server::{Faults, Rules};

use crate::world::{Device, World, vault_id};

/// Set it to run one seed and print what happens.
const SEED: &str = "SYNC_SIMULATION_SEED";
const SEEDS: usize = 20;
/// These found faults that no short test shows.
const FOUND: [u64; 4] = [135, 271, 355, 2937];
const THREADS: usize = 2;
const STEPS: usize = 150;

const PATHS: [&str; 14] = [
    "a.md",
    "b.md",
    "c.md",
    "list.txt",
    "picture.png",
    "scan.pdf",
    "folder/a.md",
    "folder/b.md",
    "folder/picture.png",
    "folder/deep/c.md",
    "other/a.md",
    "other/deep/c.md",
    "Ação/coração.md",
    "Ação/b.md",
];
/// Never syncs. What somebody moves there is deleted on the server.
const PRIVATE: &str = "Private";
const FOLDERS: [&str; 5] = ["folder", "folder/deep", "other", "Ação", "new"];

pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((mixed ^ (mixed >> 31)) % limit as u64).unwrap()
    }

    pub fn pick<'a, T>(&mut self, choices: &'a [T]) -> &'a T {
        &choices[self.below(choices.len())]
    }

    pub fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }
}

fn all_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| word.starts_with("word"))
}

pub fn words(text: &str) -> BTreeSet<String> {
    all_words(text).map(str::to_owned).collect()
}

pub fn copies(text: &str, word: &str) -> usize {
    all_words(text).filter(|other| *other == word).count()
}

fn synced(device: &Device) -> BTreeMap<String, String> {
    let mut tree = device.tree();
    tree.retain(|path, _| !path.starts_with(PRIVATE));
    tree
}

/// The files of the state of a device.
type Backup = Vec<(PathBuf, Vec<u8>)>;

struct Simulation {
    dice: Dice,
    world: World,
    devices: Vec<Device>,
    is_offline: Vec<bool>,
    backups: Vec<Option<Backup>>,
    words: usize,
    written: BTreeSet<String>,
    removed: BTreeSet<String>,
    /// The devices where a person removed one copy of a word and left another. Two such changes
    /// together leave none.
    thinned: BTreeMap<String, BTreeSet<usize>>,
    /// Whether notes only get copies out of sync and never move there.
    only_copies: bool,
    is_shown: bool,
}

impl Simulation {
    fn new(seed: u64, is_shown: bool) -> Self {
        let mut dice = Dice(seed);
        let world = World::new();
        world.server.set_rules(Rules {
            has_batch: dice.percent(70),
            rename_leaves_tombstone: dice.percent(50),
            history_follows_rename: dice.percent(50),
            refresh_rotates: false,
            ..Rules::default()
        });
        let count = 2 + dice.below(3);
        let mut devices: Vec<_> = (0..count).map(|number| world.device(number)).collect();
        if count < 4 && dice.percent(50) {
            let close = |rule: &mut sync::PathRule| rule.restricted = true;
            let client = &devices[0].client;
            client
                .change_path_rule(&vault_id(), "other/", close)
                .unwrap();
        }
        for device in &mut devices {
            device.preferences.excluded_paths = vec![PRIVATE.to_owned()];
        }
        let mut simulation = Self {
            devices,
            dice,
            world,
            is_offline: vec![false; count],
            backups: vec![None; count],
            words: 0,
            written: BTreeSet::new(),
            removed: BTreeSet::new(),
            thinned: BTreeMap::new(),
            only_copies: seed.is_multiple_of(2),
            is_shown,
        };
        for device in 0..count {
            for _ in 0..simulation.dice.below(4) {
                simulation.create(device);
            }
        }
        simulation
    }

    fn show(&self, device: usize, action: fmt::Arguments<'_>) {
        if self.is_shown {
            let now = self.world.clock.now();
            let since = now.duration_since(UNIX_EPOCH).unwrap().as_secs();
            eprintln!("{device} {since} {action}");
        }
    }

    fn word(&mut self) -> String {
        self.words += 1;
        format!("word{}", self.words)
    }

    fn existing(&mut self, device: usize) -> Option<(String, String)> {
        let tree: Vec<_> = synced(&self.devices[device]).into_iter().collect();
        (!tree.is_empty()).then(|| self.dice.pick(&tree).clone())
    }

    /// A person sees `before` and leaves `after`.
    fn person_changed(&mut self, device: usize, before: &str, after: &str) {
        let left = words(after);
        for word in words(before) {
            if !left.contains(&word) {
                self.removed.insert(word);
            } else if copies(after, &word) < copies(before, &word) {
                let devices = self.thinned.entry(word.clone()).or_default();
                devices.insert(device);
                if devices.len() > 1 {
                    self.removed.insert(word);
                }
            }
        }
    }

    fn save(&mut self, device: usize, path: &str, text: &str) {
        self.written.extend(words(text));
        let is_in_app = self.dice.percent(60);
        let device = &self.devices[device];
        if is_in_app {
            device.write(path, text);
        } else {
            let location = device.root().join(path);
            fs::create_dir_all(location.parent().unwrap()).unwrap();
            fs::write(location, text).unwrap();
        }
    }

    fn create(&mut self, device: usize) {
        let path = *self.dice.pick(&PATHS);
        if self.devices[device].root().join(path).exists() {
            return;
        }
        let mut text = String::new();
        for _ in 0..self.dice.below(6) {
            text += &format!("Line {}\n", self.word());
        }
        self.show(device, format_args!("creates {path}: {text:?}"));
        self.save(device, path, &text);
    }

    fn edit(&mut self, device: usize) {
        let Some((path, before)) = self.existing(device) else {
            return self.create(device);
        };
        let mut lines: Vec<String> = before.lines().map(str::to_owned).collect();
        for _ in 0..=self.dice.below(2) {
            let line = self.dice.below(lines.len() + 1);
            match self.dice.below(10) {
                0..5 => {
                    let word = self.word();
                    lines.insert(line, format!("Line {word}"));
                }
                5..8 if line < lines.len() => {
                    let word = self.word();
                    lines[line] += &format!(" {word}");
                }
                _ if line < lines.len() => {
                    lines.remove(line);
                }
                _ => {}
            }
        }
        let after: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.show(device, format_args!("edits {path}: {after:?}"));
        self.person_changed(device, &before, &after);
        self.save(device, &path, &after);
    }

    fn delete(&mut self, device: usize) {
        let Some((path, before)) = self.existing(device) else {
            return;
        };
        self.show(device, format_args!("deletes {path}"));
        self.person_changed(device, &before, "");
        if self.dice.percent(60) {
            self.devices[device]
                .vault()
                .refresh(&vault::VaultPath::root())
                .unwrap();
            self.devices[device].vault().rescan().unwrap();
            self.devices[device].delete(&path);
        } else {
            fs::remove_file(self.devices[device].root().join(path)).unwrap();
        }
    }

    fn rename(&mut self, device: usize) {
        let (from, to) = if self.dice.percent(75) {
            let Some((from, _)) = self.existing(device) else {
                return;
            };
            let to = *self.dice.pick(&PATHS);
            if self.dice.percent(20) {
                if self.only_copies {
                    return self.copy_out(device, &from, to);
                }
                (from, format!("{PRIVATE}/{to}"))
            } else {
                (from, to.to_owned())
            }
        } else {
            let from = *self.dice.pick(&FOLDERS);
            (from.to_owned(), (*self.dice.pick(&FOLDERS)).to_owned())
        };
        let root = self.devices[device].root().to_owned();
        if !root.join(&from).exists() || root.join(&to).exists() || to.starts_with(&from) {
            return;
        }
        self.show(device, format_args!("renames {from} to {to}"));
        if self.dice.percent(60) {
            self.devices[device].vault().rescan().unwrap();
            self.devices[device].rename(&from, &to);
        } else {
            fs::create_dir_all(root.join(&to).parent().unwrap()).unwrap();
            fs::rename(root.join(from), root.join(to)).unwrap();
        }
    }

    fn copy_out(&mut self, device: usize, from: &str, to: &str) {
        self.show(device, format_args!("copies {from} out of sync as {to}"));
        let device = &mut self.devices[device];
        let to = device.root().join(PRIVATE).join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(device.root().join(from), to).unwrap();
        device.fuse.light(0);
        device.vault().rescan().unwrap();
        device.tick();
    }

    fn decide(&mut self, device: usize) {
        let conflicts = self.devices[device].attempt(|device| device.engine().conflicts());
        let conflicts = conflicts.unwrap_or_default();
        if conflicts.is_empty() {
            return;
        }
        let note = self.dice.pick(&conflicts).clone();
        let Ok(blob) = self.devices[device].vault().read_bytes(&note) else {
            return;
        };
        let before = String::from_utf8(blob.bytes).unwrap();
        let both: String = before
            .lines()
            .filter(|line| {
                !["<<<<<<<", "=======", ">>>>>>>"]
                    .iter()
                    .any(|mark| line.starts_with(mark))
            })
            .map(|line| format!("{line}\n"))
            .collect();
        let resolution = match self.dice.below(3) {
            0 => Resolution::KeepLocal,
            1 => Resolution::KeepRemote,
            _ => Resolution::Use(both.clone()),
        };
        self.show(
            device,
            format_args!("decides {note}: {resolution:?} in {before:?}"),
        );
        self.devices[device].attempt(|device| {
            let engine = device.engine();
            match engine.resolve(&note, resolution) {
                Ok(()) | Err(ResolveError::Sync(_)) => {}
                Err(ResolveError::Ambiguous(_)) => {
                    engine.resolve(&note, Resolution::Use(both)).unwrap();
                }
                Err(error) => panic!("{error}"),
            }
        });
        let after = self.devices[device].text(note.as_str());
        self.person_changed(device, &before, &after);
    }

    /// Restarts a device, sometimes with the state of an earlier start, as after a power cut, and
    /// sometimes without any.
    fn restart(&mut self, device: usize) {
        self.devices[device].close();
        let files = ["", "-wal", "-shm"].map(|suffix| {
            let root = self.devices[device].root();
            root.join(format!(".pitaya/sync.db{suffix}"))
        });
        let state = files
            .iter()
            .filter_map(|file| Some((file.clone(), fs::read(file).ok()?)))
            .collect::<Backup>();
        let replacement = match self.dice.below(10) {
            0 => Some(Backup::new()),
            1..4 if !self.only_copies => self.backups[device].take(),
            _ => None,
        };
        self.show(
            device,
            format_args!("restarts, with older state: {}", replacement.is_some()),
        );
        if let Some(replacement) = replacement {
            for (file, _) in &state {
                fs::remove_file(file).unwrap();
            }
            for (file, content) in replacement {
                fs::write(file, content).unwrap();
            }
        } else {
            self.backups[device] = Some(state);
        }
        self.devices[device].reopen();
    }

    fn step(&mut self) {
        let device = self.dice.below(self.devices.len());
        match self.dice.below(100) {
            0..34 => self.edit(device),
            34..42 => self.create(device),
            42..50 => self.delete(device),
            50..62 => self.rename(device),
            62..67 => self.decide(device),
            67..75 => {
                self.is_offline[device] = !self.is_offline[device];
                self.show(device, format_args!("offline: {}", self.is_offline[device]));
                let id = self.devices[device].client.device_id().unwrap();
                self.world
                    .server
                    .set_offline(id.as_str(), self.is_offline[device]);
            }
            75..83 => {
                let steps = i64::try_from(self.dice.below(60)).unwrap() + 1;
                self.show(device, format_args!("crashes in {steps} steps"));
                self.devices[device].fuse.light(steps);
            }
            83..88 => self.restart(device),
            88..90 => self.world.server.expire_access_tokens(),
            90..92 => self.world.server.drop_old_events(&vault_id()),
            _ => self.devices[device].vault().rescan().unwrap(),
        }
        for _ in 0..self.dice.below(4) {
            let device = self.dice.below(self.devices.len());
            self.show(device, format_args!("ticks"));
            self.devices[device].tick();
        }
        let seconds = [0, 0, 1, 5, 40][self.dice.below(5)];
        self.world.wait(seconds);
    }

    fn show_logs(&mut self) {
        for device in self.devices.iter_mut().filter(|_| self.is_shown) {
            for activity in device.engine().activities(500).unwrap().iter().rev() {
                let since = activity.at.duration_since(UNIX_EPOCH).unwrap().as_secs();
                eprintln!("{} {since} {activity}", device.number);
            }
        }
    }

    fn finish(&mut self) {
        self.world.server.set_faults(Faults::default());
        for device in &mut self.devices {
            device.fuse.light(0);
            let id = device.client.device_id().unwrap();
            self.world.server.set_offline(id.as_str(), false);
            device.vault().rescan().unwrap();
            device.tick();
            device.engine().sync_now();
        }
        for _ in 0..20 {
            self.world.settle(&mut self.devices);
            let mut has_conflicts = false;
            for device in 0..self.devices.len() {
                while !self.devices[device].engine().conflicts().is_empty() {
                    has_conflicts = true;
                    self.decide(device);
                }
            }
            if !has_conflicts && !self.give_other_names() {
                return;
            }
        }
        panic!("the conflicts do not end");
    }

    /// Does what a file asks for that waits because its name is taken.
    fn give_other_names(&mut self) -> bool {
        let mut has_renamed = false;
        for device in 0..self.devices.len() {
            for waiting in self.devices[device].engine().status().waiting {
                if waiting.reason.contains("another name") && !waiting.path.starts_with(".pitaya/")
                {
                    let to = format!("{device} {}", waiting.path.replace('/', " "));
                    self.show(device, format_args!("renames {} to {to}", waiting.path));
                    self.devices[device].rename(&waiting.path, &to);
                    has_renamed = true;
                }
            }
        }
        has_renamed
    }

    fn check(&mut self) {
        let mut remote = self.devices[0].remote_tree();
        // A device that goes back to an older state can leave one behind, and no device shows it.
        remote.retain(|path, _| !path.ends_with("Thumbs.db"));
        for device in &mut self.devices {
            let number = device.number;
            pretty_assertions::assert_eq!(synced(device), remote, "device {number}");
            assert!(device.engine().status().waiting.is_empty());
            assert_eq!(device.starts(), 0);
            let log = device.engine().activities(usize::MAX >> 1).unwrap();
            let has_erased = log.iter().any(|entry| entry.kind == ActivityKind::Erased);
            assert!(!self.only_copies || !has_erased, "erased by {number}");
        }
        let trees = self.devices.iter().map(Device::tree);
        let kept: BTreeSet<String> = trees
            .flat_map(BTreeMap::into_values)
            .flat_map(|text| words(&text))
            .collect();
        let lost: Vec<_> = self
            .written
            .iter()
            .filter(|word| !self.removed.contains(*word) && !kept.contains(*word))
            .collect();
        assert!(lost.is_empty(), "lost {lost:?} from {remote:#?}");
    }
}

pub struct Printer;

impl Log for Printer {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.target().starts_with("sync_engine")
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            eprintln!("    {}", record.args());
        }
    }

    fn flush(&self) {}
}

pub fn faults(seed: u64) -> Faults {
    Faults {
        refuse: 40,
        busy: 20,
        lose: 40,
        cut: 20,
        repeat: 40,
        shuffle: 200,
        clean: if seed % 5 == 3 { 30 } else { 0 },
        seed,
    }
}

fn simulate(seed: u64, is_shown: bool) {
    let mut simulation = Simulation::new(seed, is_shown);
    simulation.world.server.set_faults(faults(seed));
    for _ in 0..STEPS {
        simulation.step();
    }
    simulation.finish();
    simulation.show_logs();
    simulation.check();
}

#[test]
fn devices_end_with_the_same_files_and_lose_no_word() {
    if let Ok(seed) = env::var(SEED) {
        log::set_logger(&Printer).unwrap();
        log::set_max_level(LevelFilter::Trace);
        return simulate(seed.parse().unwrap(), true);
    }
    thread::scope(|scope| {
        for thread in 0..THREADS {
            scope.spawn(move || {
                let seeds = (0..SEEDS as u64).chain(FOUND);
                for seed in seeds.skip(thread).step_by(THREADS) {
                    let run = catch_unwind(AssertUnwindSafe(|| simulate(seed, false)));
                    assert!(run.is_ok(), "run {SEED}={seed} to see it");
                }
            });
        }
    });
}
