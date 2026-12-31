//! Several devices that write in one note, some of them live and some alone, in an order that a
//! seed decides. They join and leave the others, crash, and decide conflicts late or never. No word
//! may go that nobody removed, and the markers of a conflict never get to the server.

use std::{
    collections::BTreeSet,
    env, fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use log::LevelFilter;
use sync::{ContentHash, SyncPath};
use sync_engine::{LiveRole, OpenNotes, Resolution, ResolveError};
use sync_test_server::{Faults, Rules};
use vault::{Revision, VaultPath};

use crate::{
    simulation::{Dice, Printer, copies, faults, words},
    world::{Device, World, place},
};

/// Set it to run one seed and print what happens.
const SEED: &str = "SYNC_LIVE_SEED";
const SEEDS: usize = 20;
const THREADS: usize = 2;
const STEPS: usize = 120;
const NOTE: &str = "note.md";
const MARKER: &str = "<<<<<<<";

/// The open note of a device that is with the others.
struct Open {
    file: PathBuf,
    saved: String,
    text: String,
}

impl Open {
    fn save(&mut self) {
        if self.saved != self.text {
            fs::write(&self.file, &self.text).unwrap();
            self.saved.clone_from(&self.text);
        }
    }
}

type Shown = Arc<Mutex<Option<Open>>>;

struct Notes(Shown);

impl OpenNotes for Notes {
    fn has_unsaved(&self, _: &VaultPath) -> bool {
        let open = self.0.lock().unwrap();
        open.as_ref().is_some_and(|open| open.saved != open.text)
    }

    fn save(&self, _: &VaultPath) {
        if let Some(open) = self.0.lock().unwrap().as_mut() {
            open.save();
        }
    }

    fn has_reached_others(&self, _: &VaultPath, _: Revision) -> bool {
        true
    }
}

struct Simulation {
    dice: Dice,
    world: World,
    devices: Vec<Device>,
    shown: Vec<Shown>,
    /// The devices that share the text, and the first one sends the file.
    room: Vec<usize>,
    /// Whether the server still counts someone as there whose connection broke.
    has_ghost: bool,
    /// The devices that lost the others and go on alone until their app closes the note.
    alone: BTreeSet<usize>,
    shared: String,
    words: usize,
    written: BTreeSet<String>,
    removed: BTreeSet<String>,
    is_shown: bool,
}

fn path() -> SyncPath {
    NOTE.parse().unwrap()
}

impl Simulation {
    fn new(seed: u64, is_shown: bool) -> Self {
        let mut dice = Dice(seed);
        let world = World::new();
        world.server.set_rules(Rules {
            refresh_rotates: false,
            ..Rules::default()
        });
        let count = 2 + dice.below(3);
        let mut devices: Vec<_> = (0..count).map(|number| world.device(number)).collect();
        let shown: Vec<Shown> = devices.iter().map(|_| Shown::default()).collect();
        for (device, shown) in devices.iter_mut().zip(&shown) {
            let shown = shown.clone();
            device.notes = Arc::new(move || Box::new(Notes(shown.clone())));
        }
        let mut simulation = Self {
            dice,
            world,
            devices,
            shown,
            room: Vec::new(),
            has_ghost: false,
            alone: BTreeSet::new(),
            shared: String::new(),
            words: 0,
            written: BTreeSet::new(),
            removed: BTreeSet::new(),
            is_shown,
        };
        let text: String = (0..6)
            .map(|_| format!("Line {}\n\n", simulation.word()))
            .collect();
        simulation.written.extend(words(&text));
        simulation.devices[0].write(NOTE, &text);
        simulation.world.settle(&mut simulation.devices);
        simulation
    }

    fn show(&self, device: usize, action: &str) {
        if self.is_shown {
            eprintln!("{device} {action}");
        }
    }

    fn word(&mut self) -> String {
        self.words += 1;
        format!("word{}", self.words)
    }

    fn person_changed(&mut self, before: &str, after: &str) {
        self.written.extend(words(after));
        // Two people can each remove one copy of a word that a merge doubled.
        let is_gone = |word: &String| copies(after, word) < copies(before, word);
        self.removed
            .extend(words(before).into_iter().filter(is_gone));
    }

    fn changed(&mut self, before: &str) -> String {
        let mut lines: Vec<String> = before.lines().map(str::to_owned).collect();
        let mut is_marked = false;
        let free: Vec<usize> = (0..lines.len())
            .filter(|&line| {
                is_marked |= lines[line].starts_with(MARKER);
                let is_free = !is_marked;
                is_marked &= !lines[line].starts_with(">>>>>>>");
                is_free
            })
            .collect();
        let Some(&line) = (!free.is_empty()).then(|| self.dice.pick(&free)) else {
            return format!("{before}Line {}\n", self.word());
        };
        match self.dice.below(10) {
            0..5 => {
                let word = self.word();
                lines.insert(line, format!("Line {word}"));
            }
            5..9 => {
                let word = self.word();
                lines[line] += &format!(" {word}");
            }
            _ => drop(lines.remove(line)),
        }
        lines.iter().map(|line| format!("{line}\n")).collect()
    }

    fn share(&mut self, text: String) {
        for &member in &self.room {
            let mut shown = self.shown[member].lock().unwrap();
            shown.as_mut().unwrap().text.clone_from(&text);
        }
        self.shared = text;
    }

    fn save(&mut self, device: usize) {
        if let Some(open) = self.shown[device].lock().unwrap().as_mut() {
            open.save();
        }
    }

    fn edit(&mut self, device: usize) {
        let is_live = self.room.contains(&device);
        let before = if is_live {
            self.shared.clone()
        } else {
            self.devices[device].text(NOTE)
        };
        let after = self.changed(&before);
        self.show(device, &format!("edits, live: {is_live}: {after:?}"));
        self.person_changed(&before, &after);
        if is_live {
            self.share(after);
        } else {
            self.devices[device].write(NOTE, &after);
        }
    }

    /// The app shares only a note whose file is on the server.
    fn join(&mut self, device: usize) {
        let mut file = self.devices[device].text(NOTE);
        let settled = self.devices[device].engine().settled_content(&path());
        if settled != Some(ContentHash::of(file.as_bytes())) {
            return;
        }
        self.show(device, "joins");
        if !self.set_role(device, Some(LiveRole::Waiting)) {
            return;
        }
        let known = file.clone();
        if self.dice.percent(30) {
            // The person goes on writing until the connection is there.
            file += &format!("Line {}\n", self.word());
            self.person_changed(&known, &file);
            self.devices[device].write(NOTE, &file);
            self.devices[device].tick();
            if self.devices[device].engine.is_none() {
                return self.crash(device);
            }
        }
        let shared = self.shared.clone();
        let is_newer =
            |device: &mut Device| device.engine().is_file_newer_than_shared(&path(), &shared);
        let is_file_newer = self.room.is_empty()
            && !self.has_ghost
            && match self.devices[device].attempt(is_newer) {
                Some(answer) => answer.unwrap_or(false),
                None => return self.crash(device),
            };
        if is_file_newer {
            self.shared.clone_from(&file);
        } else {
            let shared = self.shared.clone();
            let adopt = |device: &mut Device| device.engine().adopt_shared(&path(), &shared);
            match self.devices[device].attempt(adopt) {
                Some(Ok(())) => {}
                _ => return self.crash(device),
            }
            if let Some(typed) = file.strip_prefix(&known).filter(|typed| !typed.is_empty()) {
                self.share(format!("{shared}{typed}"));
            }
        }
        *self.shown[device].lock().unwrap() = Some(Open {
            file: self.devices[device].root().join(NOTE),
            saved: file,
            text: self.shared.clone(),
        });
        self.room.push(device);
        if self.dice.percent(20) {
            if self.dice.percent(50) {
                self.save(device);
            }
            return self.crash(device);
        }
        self.give_role(device);
        // Until the two know each other, nobody keeps the file.
        let keeper = self.room[0];
        if keeper != device
            && self.dice.percent(50)
            && self.set_role(keeper, Some(LiveRole::Follower))
        {
            self.give_role(keeper);
        }
    }

    fn set_role(&mut self, device: usize, role: Option<LiveRole>) -> bool {
        self.show(device, &format!("gets the role {role:?}"));
        let set = |device: &mut Device| device.engine().set_live_role(&path(), role);
        self.devices[device].attempt(set).unwrap().is_ok()
    }

    fn give_role(&mut self, device: usize) {
        self.save(device);
        let role = if self.room[0] == device && !self.has_ghost {
            LiveRole::Leader
        } else {
            LiveRole::Follower
        };
        self.set_role(device, Some(role));
    }

    fn leave(&mut self, device: usize) {
        self.show(device, "leaves");
        self.save(device);
        self.forget(device);
        self.set_role(device, None);
        if let Some(&next) = self.room.first() {
            self.give_role(next);
        }
    }

    fn lose_others(&mut self, device: usize) {
        self.show(device, "loses the others");
        self.save(device);
        self.forget(device);
        self.alone.insert(device);
        self.leave_ghost();
        // The app hears of it later than the person writes.
        for _ in 0..self.dice.below(3) {
            self.edit(device);
        }
        self.set_role(device, Some(LiveRole::Waiting));
        if let Some(&next) = self.room.first() {
            self.give_role(next);
        }
    }

    /// Someone who was cut off leaves the room without a goodbye.
    fn leave_ghost(&mut self) {
        self.has_ghost = self.room.is_empty() && self.dice.percent(50);
    }

    fn forget_ghost(&mut self) {
        if self.has_ghost {
            self.show(
                0,
                "is the first to know that the one who was cut off is gone",
            );
            self.has_ghost = false;
            if let Some(&next) = self.room.first() {
                self.give_role(next);
            }
        }
    }

    fn close(&mut self, device: usize) {
        self.show(device, "closes the note");
        self.alone.remove(&device);
        self.set_role(device, None);
        if self.dice.percent(50) {
            self.crash(device);
        }
    }

    fn forget(&mut self, device: usize) {
        *self.shown[device].lock().unwrap() = None;
        self.room.retain(|member| *member != device);
    }

    fn crash(&mut self, device: usize) {
        self.show(device, "crashes");
        let was_live = self.room.contains(&device);
        self.forget(device);
        self.alone.remove(&device);
        if was_live {
            self.leave_ghost();
        }
        self.devices[device].restart();
        if was_live && let Some(&next) = self.room.first() {
            self.give_role(next);
        } else if was_live {
            let (shared, file) = (self.shared.clone(), self.devices[device].text(NOTE));
            self.person_changed(&shared, &file);
        }
    }

    fn tick(&mut self, device: usize) {
        self.show(device, "ticks");
        self.devices[device].tick();
        self.hear_file(device);
        if self.devices[device].engine.is_none() {
            self.crash(device);
        }
    }

    /// The app shows everyone what sync wrote into the file.
    fn hear_file(&mut self, device: usize) {
        let file = self.devices[device].text(NOTE);
        let mut shown = self.shown[device].lock().unwrap();
        let Some(open) = shown.as_mut().filter(|open| open.saved != file) else {
            return;
        };
        assert_eq!(open.saved, open.text, "sync wrote over unsaved text");
        open.saved.clone_from(&file);
        drop(shown);
        self.show(device, &format!("shares what sync wrote: {file:?}"));
        self.share(file);
    }

    fn decide(&mut self, device: usize) {
        let conflicts = self.devices[device].engine().conflicts();
        if conflicts.is_empty() {
            return;
        }
        self.save(device);
        let before = self.devices[device].text(NOTE);
        let both: String = before
            .lines()
            .filter(|line| {
                ![MARKER, "=======", ">>>>>>>"]
                    .iter()
                    .any(|mark| line.starts_with(mark))
            })
            .map(|line| format!("{line}\n"))
            .collect();
        let resolution = match self.dice.below(3) {
            0 => Resolution::KeepLocal,
            1 => Resolution::KeepRemote,
            _ => Resolution::Use(both),
        };
        self.show(device, &format!("decides {resolution:?} in {before:?}"));
        match self.devices[device]
            .engine()
            .resolve(&place(NOTE), resolution)
        {
            Ok(()) | Err(ResolveError::Sync(_)) => {}
            Err(error) => panic!("{error}"),
        }
        let after = self.devices[device].text(NOTE);
        self.person_changed(&before, &after);
        self.hear_file(device);
    }

    fn step(&mut self) {
        if self.dice.percent(20) {
            self.forget_ghost();
        }
        let device = self.dice.below(self.devices.len());
        let is_live = self.room.contains(&device);
        match self.dice.below(100) {
            0..45 => self.edit(device),
            45..60 if self.alone.contains(&device) => self.close(device),
            45..53 if is_live => self.leave(device),
            53..60 if is_live => self.lose_others(device),
            45..60 => self.join(device),
            60..64 => self.decide(device),
            64..70 => self.crash(device),
            _ => self.save(device),
        }
        for _ in 0..self.dice.below(5) {
            let device = self.dice.below(self.devices.len());
            self.tick(device);
        }
        let seconds = [0, 0, 1, 5, 25][self.dice.below(5)];
        self.world.wait(seconds);
    }

    fn finish(&mut self) {
        self.forget_ghost();
        for device in self.room.clone() {
            self.leave(device);
        }
        for device in self.alone.clone() {
            self.close(device);
        }
        self.world.server.set_faults(Faults::default());
        for _ in 0..20 {
            self.world.settle(&mut self.devices);
            let mut has_conflicts = false;
            for device in 0..self.devices.len() {
                has_conflicts |= !self.devices[device].engine().conflicts().is_empty();
                self.decide(device);
            }
            if !has_conflicts {
                return;
            }
        }
        panic!("the conflicts do not end");
    }

    fn check(&self) {
        let files = self.devices[0].files();
        let history = files.history(&path()).unwrap();
        for version in history.iter().filter(|version| !version.is_purged) {
            let content = files.download(&path(), Some(version.version)).unwrap();
            let text = String::from_utf8(content.bytes).unwrap();
            assert!(!text.contains(MARKER), "sent {}: {text}", version.version);
        }
        let sent = &self.devices[0].remote_tree()[NOTE];
        for device in &self.devices {
            assert_eq!(&device.text(NOTE), sent, "device {}", device.number);
            assert_eq!(device.starts(), 0);
        }
        let kept = words(sent);
        let lost = self.written.difference(&self.removed);
        let lost: Vec<_> = lost.filter(|word| !kept.contains(*word)).collect();
        assert!(lost.is_empty(), "lost {lost:?} from {sent}");
    }
}

fn simulate(seed: u64, is_shown: bool) {
    let mut simulation = Simulation::new(seed, is_shown);
    simulation.world.server.set_faults(faults(seed));
    for _ in 0..STEPS {
        simulation.step();
    }
    simulation.finish();
    simulation.check();
}

#[test]
fn a_note_that_some_share_live_loses_no_word() {
    if let Ok(seed) = env::var(SEED) {
        log::set_logger(&Printer).unwrap();
        log::set_max_level(LevelFilter::Trace);
        return simulate(seed.parse().unwrap(), true);
    }
    thread::scope(|scope| {
        for thread in 0..THREADS {
            scope.spawn(move || {
                for seed in (0..SEEDS as u64).skip(thread).step_by(THREADS) {
                    let run = catch_unwind(AssertUnwindSafe(|| simulate(seed, false)));
                    assert!(run.is_ok(), "run {SEED}={seed} to see it");
                }
            });
        }
    });
}
