//! Several devices with a note open in the real app's way: a [`Sharing`] with the others, a file, and
//! an engine that syncs it, over connections that break without a word. Everyone changes only their
//! own lines, so nothing should be repeated, come back or be lost.

use std::{
    collections::{BTreeSet, VecDeque},
    env,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use collab::{Attempts, Edit, FileRole, LocalNote, Me, Session, Sharing, Status, Step};
use log::LevelFilter;
use merge::text_edits;
use sync::{
    ContentHash, SyncPath, UserId,
    collab::{CloseReason, ControlMessage, FrameOp, Peer, ServerFrame},
};
use sync_engine::{LiveRole, OpenNotes, Resolution};
use sync_test_server::Rules;
use vault::{Revision, Vault, VaultPath};

use crate::{
    simulation::{Dice, Printer, copies, words},
    world::{Device, World, place},
};

const SEED: &str = "SYNC_ROOM_SEED";
const COUNT: &str = "SYNC_ROOM_SEEDS";
const SEEDS: u64 = 40;
const THREADS: u64 = 4;
const STEPS: usize = 10;
const NOTE: &str = "note.md";
const MARKER: &str = "<<<<<<<";
/// No word has it at first.
const LETTER: char = 'x';

const SERVER_PING: Duration = Duration::from_secs(10);
const SERVER_PATIENCE: Duration = Duration::from_secs(40);
const CLIENT_PATIENCE: Duration = Duration::from_secs(30);
const LONGEST_JUMP: u64 = 500;

#[derive(Clone)]
enum Said {
    Control(ControlMessage),
    Frame(FrameOp, String, Vec<u8>),
}

/// A connection between a device and the room.
struct Line {
    id: String,
    device: usize,
    /// Nothing goes through any more, and neither end knows it.
    is_dead: bool,
    died: Option<Instant>,
    is_known_there: bool,
    is_known_here: bool,
    heard: Instant,
    pinged: Instant,
    up: VecDeque<Up>,
    down: VecDeque<Said>,
}

enum Up {
    Frame(FrameOp, Vec<u8>),
    Compact(Vec<u8>, u64),
    Close,
}

/// What the server keeps of the note.
#[derive(Default)]
struct Room {
    compacted: Option<Vec<u8>>,
    updates: Vec<(u64, Vec<u8>)>,
    number: u64,
    lines: Vec<Line>,
}

/// An open note, as `LiveNote` and the document of the app keep it.
struct Open {
    sharing: Option<Sharing>,
    text: String,
    attempts: Attempts,
    retry_at: Option<Instant>,
}

type Unsaved = Arc<Mutex<Page>>;

/// The text of the editor, and what is in the file.
#[derive(Default)]
struct Page {
    vault: Option<Vault>,
    text: String,
    saved: String,
    reaches_others: bool,
}

struct Notes(Unsaved);

impl OpenNotes for Notes {
    fn has_unsaved(&self, _: &VaultPath) -> bool {
        let page = self.0.lock().unwrap();
        page.vault.is_some() && page.text != page.saved
    }

    fn save(&self, _: &VaultPath) {
        self.0.lock().unwrap().save();
    }

    fn has_reached_others(&self, _: &VaultPath, file: Revision) -> bool {
        let page = self.0.lock().unwrap();
        page.reaches_others && Revision::of(page.saved.as_bytes()) == file
    }
}

impl Page {
    fn save(&mut self) {
        if let Some(vault) = &self.vault
            && self.saved != self.text
        {
            let note = place(NOTE);
            let revision = vault.read_bytes(&note).unwrap().revision;
            vault
                .replace(&note, revision, self.text.as_bytes())
                .unwrap();
            self.saved.clone_from(&self.text);
        }
    }
}

struct Simulation {
    dice: Dice,
    world: World,
    devices: Vec<Device>,
    pages: Vec<Unsaved>,
    open: Vec<Option<Open>>,
    is_offline: Vec<bool>,
    room: Room,
    began: Instant,
    now: Instant,
    words: usize,
    written: BTreeSet<String>,
    removed: BTreeSet<String>,
    /// Words that a crash may have taken, or that a person decided about in a conflict.
    unclear: BTreeSet<String>,
    conflicts: usize,
    is_shown: bool,
}

fn plain(text: &str) -> String {
    text.replace(LETTER, "")
}

/// Also when the word of someone else stands right beside it.
fn is_within(text: &str, word: &str) -> bool {
    let mut after = text
        .match_indices(word)
        .map(|(at, _)| &text[at + word.len()..]);
    after.any(|after| !after.starts_with(|character: char| character.is_ascii_digit()))
}

/// Of a person who types a letter, the others get only that, and not the whole word.
fn typed(before: &str, (range, text): (Range<usize>, String)) -> Edit {
    let old = &before[range.clone()];
    let same = old.chars().zip(text.chars());
    let at = same.take_while(|(old, new)| old == new).count();
    if text[at..].strip_prefix(LETTER) != Some(&old[at..]) {
        return Edit { range, text };
    }
    Edit {
        range: range.start + at..range.start + at,
        text: LETTER.to_string(),
    }
}

fn path() -> SyncPath {
    NOTE.parse().unwrap()
}

fn me(device: usize) -> Me {
    Me {
        id: UserId::new(format!("person {device}")),
        name: format!("person {device}"),
        avatar_url: None,
        syncs_files: true,
    }
}

fn peer(line: &Line) -> Peer {
    Peer {
        client_id: line.id.clone(),
        user_id: None,
        display_name: format!("person {}", line.device),
        avatar_url: None,
        can_write: true,
    }
}

impl Simulation {
    fn new(seed: u64, is_shown: bool) -> Self {
        let mut dice = Dice(seed);
        let world = World::new();
        world.server.set_rules(Rules {
            refresh_rotates: false,
            ..Rules::default()
        });
        let count = 2 + dice.below(2);
        let mut devices: Vec<_> = (0..count).map(|number| world.device(number)).collect();
        let pages: Vec<Unsaved> = devices.iter().map(|_| Unsaved::default()).collect();
        for (device, page) in devices.iter_mut().zip(&pages) {
            let page = page.clone();
            device.notes = Arc::new(move || Box::new(Notes(page.clone())));
        }
        let now = Instant::now();
        let mut simulation = Self {
            dice,
            world,
            open: devices.iter().map(|_| None).collect(),
            is_offline: vec![false; count],
            devices,
            pages,
            room: Room::default(),
            began: now,
            now,
            words: 0,
            written: BTreeSet::new(),
            removed: BTreeSet::new(),
            unclear: BTreeSet::new(),
            conflicts: 0,
            is_shown,
        };
        let mut text = "# Plans\n\n".to_owned();
        for device in 0..count {
            for _ in 0..3 {
                text += &format!("- p{device} {}\n", simulation.word());
            }
        }
        simulation.devices[0].write(NOTE, &text);
        simulation.world.settle(&mut simulation.devices);
        for device in 0..count {
            simulation.open_note(device);
        }
        simulation
    }

    fn show(&self, device: usize, action: &str) {
        if self.is_shown {
            let at = self.now.duration_since(self.began).as_millis();
            eprintln!("[{at}] {device} {action}");
        }
    }

    fn word(&mut self) -> String {
        self.words += 1;
        let word = format!("word{}", self.words);
        self.written.insert(word.clone());
        word
    }

    fn open_note(&mut self, device: usize) {
        let text = self.devices[device].text(NOTE);
        *self.pages[device].lock().unwrap() = Page {
            vault: Some(self.devices[device].vault().clone()),
            text: text.clone(),
            saved: text.clone(),
            ..Page::default()
        };
        self.open[device] = Some(Open {
            sharing: None,
            text,
            attempts: Attempts::default(),
            retry_at: None,
        });
    }

    fn set_role(&mut self, device: usize, role: Option<LiveRole>) {
        self.pages[device].lock().unwrap().save();
        self.show(device, &format!("role {role:?}"));
        let engine = self.devices[device].engine();
        if let Err(error) = engine.set_live_role(&path(), role) {
            self.show(device, &format!("the role failed: {error}"));
        }
    }

    fn try_to_join(&mut self, device: usize) {
        let now = self.now;
        let Some(open) = &mut self.open[device] else {
            return;
        };
        if open.sharing.is_some() || open.retry_at.is_some_and(|at| at > now) {
            return;
        }
        open.retry_at = None;
        if self.is_offline[device] {
            return;
        }
        let page = self.pages[device].lock().unwrap();
        if page.text != page.saved {
            return;
        }
        let text = page.text.clone();
        drop(page);
        let engine = self.devices[device].engine();
        if engine.settled_content(&path()) != Some(ContentHash::of(text.as_bytes())) {
            return;
        }
        if engine
            .set_live_role(&path(), Some(LiveRole::Waiting))
            .is_err()
        {
            return;
        }
        self.show(device, "begins to share");
        let local = LocalNote {
            text: text.clone(),
            known: text.clone(),
            is_current: true,
        };
        let open = self.open[device].as_mut().unwrap();
        open.text = text;
        open.sharing = Some(Sharing::new(Session::new(local, me(device), now)));
        self.act(device);
    }

    /// Hands what changed in the editor to the others.
    fn turn(&mut self, device: usize) {
        let now = self.now;
        let text = self.pages[device].lock().unwrap().text.clone();
        let Some(open) = &mut self.open[device] else {
            return;
        };
        let Some(sharing) = &mut open.sharing else {
            open.text = text;
            return;
        };
        let session = &mut sharing.session;
        if open.text != text {
            let edits = text_edits(&open.text, &text).into_iter();
            let edits = edits.map(|edit| typed(&open.text, edit)).collect();
            assert!(session.edit_all(edits, now));
            open.text = text;
        }
        session.advance(now);
        self.act(device);
    }

    fn follow(&mut self, device: usize) {
        let open = self.open[device].as_mut().unwrap();
        if let Some(sharing) = &open.sharing {
            open.text = sharing.session.text().to_owned();
            self.pages[device].lock().unwrap().text = open.text.clone();
        }
        self.act(device);
    }

    fn act(&mut self, device: usize) {
        loop {
            let now = self.now;
            let Some(sharing) = self.sharing(device) else {
                return;
            };
            let Some(step) = sharing.next_step(now) else {
                break;
            };
            match step {
                Step::Open => self.connect(device),
                Step::Send { op, payload } => self.say(device, Up::Frame(op, payload)),
                Step::Compact { state, up_to } => self.say(device, Up::Compact(state, up_to)),
                Step::Close => self.say(device, Up::Close),
                Step::Role(role) => {
                    let role = match role {
                        FileRole::Leader => LiveRole::Leader,
                        FileRole::Follower => LiveRole::Follower,
                        FileRole::Waiting => LiveRole::Waiting,
                    };
                    self.set_role(device, Some(role));
                }
                Step::Leave(held) => {
                    self.devices[device].engine().hear_held(&path(), held);
                    self.set_role(device, None);
                }
                Step::LeaveStamps(_) | Step::KeepCopy(_) | Step::Report(_) => {}
                Step::Adopt(shared) => {
                    self.show(device, &format!("adopts {shared:?}"));
                    let engine = self.devices[device].engine();
                    if let Err(error) = engine.adopt_shared(&path(), &shared) {
                        self.show(device, &format!("no adoption: {error}"));
                    }
                }
                Step::Missed(lines) => self.devices[device].engine().hear_missed(&path(), &lines),
                Step::Weigh(shared) => {
                    let engine = self.devices[device].engine();
                    let answer = engine.is_file_newer_than_shared(&path(), &shared);
                    let is_newer = answer.unwrap_or(false);
                    self.show(device, &format!("weighs, the file is newer: {is_newer}"));
                    let open = self.open[device].as_mut().unwrap();
                    let session = &mut open.sharing.as_mut().unwrap().session;
                    session.weigh(&shared, is_newer, now);
                    let text = session.text().to_owned();
                    open.text.clone_from(&text);
                    self.pages[device].lock().unwrap().text = text;
                }
                Step::AskServer => {
                    let has_answered = !self.is_offline[device];
                    let sharing = self.sharing(device).unwrap();
                    if sharing.hear_whether_it_answers(has_answered) {
                        return self.give_up(device);
                    }
                }
                Step::LookAtFile(shared) => {
                    let engine = self.devices[device].engine();
                    let has_left = engine.has_left_shared(&path(), &shared).unwrap_or(false);
                    self.show(device, &format!("is back alone, the file left: {has_left}"));
                    let sharing = self.sharing(device).unwrap();
                    sharing.hear_whether_file_left(has_left);
                    if has_left {
                        return self.leave(device);
                    }
                }
                Step::GiveUp => return self.give_up(device),
            }
        }
        let open = self.open[device].as_mut().unwrap();
        let sharing = open.sharing.as_ref().unwrap();
        if sharing.session.status() == Status::Live {
            open.attempts.succeed();
        }
    }

    fn sharing(&mut self, device: usize) -> Option<&mut Sharing> {
        self.open[device].as_mut()?.sharing.as_mut()
    }

    fn leave(&mut self, device: usize) {
        if let Some(sharing) = self.sharing(device) {
            sharing.session.close();
            self.show(device, "leaves the room");
            self.act(device);
            self.open[device].as_mut().unwrap().sharing = None;
        }
    }

    fn give_up(&mut self, device: usize) {
        let last =
            (self.sharing(device)).map_or(Status::Closed, |sharing| sharing.session.status());
        self.leave(device);
        let (now, is_online) = (self.now, !self.is_offline[device]);
        let open = self.open[device].as_mut().unwrap();
        open.retry_at = Some(now + open.attempts.give_up(last, is_online));
    }

    fn hear_close(&mut self, device: usize, reason: CloseReason) {
        self.turn(device);
        let now = self.now;
        if let Some(sharing) = self.sharing(device) {
            sharing.receive_close(reason, now);
            self.show(device, "loses the connection");
            self.act(device);
        }
    }

    fn connect(&mut self, device: usize) {
        self.forget_line(device);
        if self.is_offline[device] || self.dice.percent(20) {
            return self.hear_close(device, CloseReason::Network);
        }
        self.room.number += 1;
        let line = Line {
            id: format!("connection-{}", self.room.number),
            device,
            is_dead: false,
            died: None,
            is_known_there: false,
            is_known_here: false,
            heard: self.now,
            pinged: self.now,
            up: VecDeque::new(),
            down: VecDeque::new(),
        };
        self.show(device, &format!("connects as {}", line.id));
        self.room.enter(line);
    }

    /// The device hung up, and the server hears it when the connection still works.
    fn forget_line(&mut self, device: usize) {
        for line in &mut self.room.lines {
            if line.device == device && !line.is_known_here {
                line.is_known_here = true;
                line.up.push_back(Up::Close);
            }
        }
    }

    fn say(&mut self, device: usize, what: Up) {
        let line =
            (self.room.lines.iter_mut()).find(|line| line.device == device && !line.is_known_here);
        if let Some(line) = line {
            line.is_known_here = matches!(what, Up::Close);
            line.up.push_back(what);
        }
    }

    fn cut(&mut self, device: usize) {
        for line in &mut self.room.lines {
            if line.device == device && !line.is_dead {
                line.is_dead = true;
                line.died = Some(self.now);
            }
        }
    }

    /// Moves what is on its way, and ends connections as each end finds out about them.
    fn carry(&mut self) {
        let now = self.now;
        self.room.take(now);
        for device in 0..self.devices.len() {
            loop {
                let line = (self.room.lines.iter_mut())
                    .find(|line| line.device == device && !line.is_known_here);
                let Some(line) = line else { break };
                if !line.is_dead
                    && let Some(said) = line.down.pop_front()
                {
                    line.heard = now;
                    self.hear(device, said);
                    continue;
                }
                let is_over =
                    line.heard + CLIENT_PATIENCE <= now || (line.is_known_there && !line.is_dead);
                if is_over {
                    line.is_known_here = true;
                    self.hear_close(device, CloseReason::Network);
                }
                break;
            }
        }
        self.room
            .lines
            .retain(|line| !(line.is_known_here && line.is_known_there));
    }

    fn hear(&mut self, device: usize, said: Said) {
        self.turn(device);
        let now = self.now;
        let Some(session) = self.open[device]
            .as_mut()
            .and_then(|open| open.sharing.as_mut())
            .map(|sharing| &mut sharing.session)
        else {
            return;
        };
        let edits = match &said {
            Said::Control(message) => session.receive_message(message.clone(), now),
            Said::Frame(op, sender, payload) => {
                let frame = ServerFrame {
                    op: *op,
                    sender,
                    payload,
                };
                session.receive_frame(frame, now)
            }
        };
        if !edits.is_empty() {
            let text = session.text().to_owned();
            self.show(device, &format!("hears {text:?}"));
        }
        self.follow(device);
    }

    /// Writes one letter into a word of anybody, also of someone who writes there at the same time.
    fn type_a_letter(&mut self, lines: &mut [String]) -> bool {
        let written: Vec<usize> = (0..lines.len())
            .filter(|&line| lines[line].starts_with("- p"))
            .collect();
        if written.is_empty() {
            return false;
        }
        let line = &mut lines[*self.dice.pick(&written)];
        let start = line.rfind(' ').unwrap() + 1;
        line.insert(start + self.dice.below(line.len() - start + 1), LETTER);
        true
    }

    fn changed(&mut self, device: usize, before: &str) -> String {
        let mut lines: Vec<String> = before.lines().map(str::to_owned).collect();
        let own = format!("- p{device} ");
        let marked = before.contains(MARKER);
        let mine: Vec<usize> = (0..lines.len())
            .filter(|&line| lines[line].starts_with(&own))
            .collect();
        if !marked && self.dice.percent(25) && self.type_a_letter(&mut lines) {
            return lines.iter().map(|line| format!("{line}\n")).collect();
        }
        match self.dice.below(10) {
            6..8 if !mine.is_empty() && !marked => {
                let line = *self.dice.pick(&mine);
                self.remove_words(&lines[line]);
                lines.remove(line);
            }
            4..6 if !mine.is_empty() && !marked => {
                let line = *self.dice.pick(&mine);
                self.remove_words(&lines[line]);
                lines[line] = format!("{own}{} instead", self.word());
            }
            2..4 if !mine.is_empty() && !marked => {
                let line = *self.dice.pick(&mine);
                lines[line] += &format!(" {}", self.word());
            }
            0..2 if !marked => {
                let line = 2 + self.dice.below(lines.len() - 1);
                lines.insert(line, format!("{own}{}", self.word()));
            }
            _ => lines.push(format!("{own}{}", self.word())),
        }
        lines.iter().map(|line| format!("{line}\n")).collect()
    }

    fn remove_words(&mut self, line: &str) {
        let line = plain(line);
        let gone = self.written.iter().filter(|word| is_within(&line, word));
        self.removed.extend(gone.cloned());
    }

    fn type_here(&mut self, device: usize) {
        let is_open = self.open[device].is_some();
        let before = if is_open {
            self.pages[device].lock().unwrap().text.clone()
        } else {
            self.devices[device].text(NOTE)
        };
        let after = self.changed(device, &before);
        self.show(device, &format!("types, open: {is_open}: {after:?}"));
        if is_open {
            self.pages[device].lock().unwrap().text = after;
            self.turn(device);
        } else {
            self.devices[device].write(NOTE, &after);
        }
    }

    /// The app ends without a goodbye.
    fn kill(&mut self, device: usize) {
        self.show(device, "is killed");
        let text = self.pages[device].lock().unwrap().text.clone();
        let file = self.devices[device].text(NOTE);
        self.unclear.extend(
            words(&plain(&text))
                .symmetric_difference(&words(&plain(&file)))
                .cloned(),
        );
        self.open[device] = None;
        *self.pages[device].lock().unwrap() = Page::default();
        self.forget_line(device);
        self.devices[device].restart();
    }

    fn close(&mut self, device: usize) {
        self.show(device, "closes the note");
        self.turn(device);
        self.leave(device);
        self.pages[device].lock().unwrap().save();
        self.open[device] = None;
        *self.pages[device].lock().unwrap() = Page::default();
    }

    fn set_offline(&mut self, device: usize, is_offline: bool) {
        self.show(device, &format!("offline: {is_offline}"));
        self.is_offline[device] = is_offline;
        let id = format!("device-{device}");
        self.world.server.set_offline(&id, is_offline);
        if is_offline {
            self.cut(device);
        } else {
            self.devices[device].engine().sync_now();
            let now = self.now;
            if let Some(open) = &mut self.open[device] {
                open.retry_at = None;
                open.attempts.start_over();
                if let Some(sharing) = &mut open.sharing {
                    sharing.session.hurry(now);
                }
            }
            self.act(device);
        }
    }

    fn reaches_others(&self, device: usize) -> bool {
        let is_there = |line: &Line| !line.is_known_here && !line.is_known_there && !line.is_dead;
        let mut lines = self.room.lines.iter();
        lines.any(|line| line.device == device && is_there(line))
    }

    fn tick(&mut self, device: usize) {
        self.room.take(self.now);
        let reaches_others = self.reaches_others(device);
        let sharing = self.open[device]
            .as_ref()
            .and_then(|open| open.sharing.as_ref());
        let is_settled = sharing.is_some_and(Sharing::is_settled);
        let mut page = self.pages[device].lock().unwrap();
        page.reaches_others = reaches_others && is_settled;
        drop(page);
        self.devices[device].tick();
        self.hear_file(device);
        self.decide(device, false);
    }

    /// The app shows what sync wrote into the file.
    fn hear_file(&mut self, device: usize) {
        if self.open[device].is_none() {
            return;
        }
        let file = self.devices[device].text(NOTE);
        let mut page = self.pages[device].lock().unwrap();
        if page.saved == file {
            return;
        }
        assert_eq!(page.saved, page.text, "sync wrote over unsaved text");
        page.saved.clone_from(&file);
        page.text.clone_from(&file);
        drop(page);
        self.show(device, &format!("shows what sync wrote: {file:?}"));
        self.turn(device);
    }

    fn decide(&mut self, device: usize, now: bool) {
        if self.devices[device].engine().conflicts().is_empty() || !(now || self.dice.percent(10)) {
            return;
        }
        self.pages[device].lock().unwrap().save();
        let before = self.devices[device].text(NOTE);
        let mut both = String::new();
        let mut is_marked = false;
        for line in before.lines() {
            is_marked |= line.starts_with(MARKER);
            if is_marked {
                self.unclear.extend(words(&plain(line)));
            }
            is_marked &= !line.starts_with(">>>>>>>");
            if ![MARKER, "=======", ">>>>>>>"]
                .iter()
                .any(|mark| line.starts_with(mark))
            {
                both += &format!("{line}\n");
            }
        }
        self.conflicts += 1;
        self.show(device, &format!("DECIDES in {before:?}"));
        let engine = self.devices[device].engine();
        if let Err(error) = engine.resolve(&place(NOTE), Resolution::Use(both)) {
            self.show(device, &format!("no decision: {error}"));
        }
        self.hear_file(device);
    }

    /// Time never jumps over what the apps do in between.
    fn pass(&mut self, milliseconds: u64) {
        let mut left = milliseconds;
        while left > 0 {
            let part = left.min(LONGEST_JUMP);
            self.pass_at_once(part);
            left -= part;
        }
    }

    fn pass_at_once(&mut self, milliseconds: u64) {
        let time = Duration::from_millis(milliseconds);
        self.now += time;
        self.world.clock.advance(time);
        self.carry();
        for device in 0..self.devices.len() {
            self.turn(device);
            if self.dice.percent(60) {
                self.pages[device].lock().unwrap().save();
            }
            self.tick(device);
            self.try_to_join(device);
        }
        self.carry();
    }

    fn step(&mut self) {
        let device = self.dice.below(self.devices.len());
        match self.dice.below(100) {
            0..60 => self.type_here(device),
            60..64 => self.cut(device),
            64..68 => {
                let is_offline = !self.is_offline[device];
                self.set_offline(device, is_offline);
            }
            68..70 if self.open[device].is_some() => self.kill(device),
            70..72 if self.open[device].is_some() => self.close(device),
            68..80 if self.open[device].is_none() => self.open_note(device),
            _ => {}
        }
        let rounds = 1 + self.dice.below(4);
        for _ in 0..rounds {
            let time = [20, 200, 1000, 4000, 12000][self.dice.below(5)];
            self.pass(time);
        }
    }

    fn finish(&mut self) {
        self.show(0, "the end begins");
        for device in 0..self.devices.len() {
            if self.is_offline[device] {
                self.set_offline(device, false);
            }
            if self.open[device].is_none() {
                self.open_note(device);
            }
        }
        for _ in 0..120 {
            self.pass(3000);
        }
        for device in 0..self.devices.len() {
            self.close(device);
        }
        for _ in 0..20 {
            self.world.settle(&mut self.devices);
            let is_open = |device: &mut Device| !device.engine().conflicts().is_empty();
            if !self.devices.iter_mut().any(is_open) {
                break;
            }
            for device in 0..self.devices.len() {
                self.decide(device, true);
            }
        }
    }

    fn check(&self) -> Found {
        let text = &self.devices[0].remote_tree()[NOTE];
        for device in &self.devices {
            assert_eq!(&device.text(NOTE), text, "device {}", device.number);
        }
        let mut found = Found {
            conflicts: self.conflicts,
            ..Found::default()
        };
        for word in &self.written {
            let is_removed = self.removed.contains(word);
            let is_unclear = self.unclear.contains(word);
            match copies(text, word) {
                0 if is_within(&plain(text), word) => {}
                0 if !is_removed && !is_unclear => found.lost.push(word.clone()),
                1 if is_removed && !is_unclear => found.back.push(word.clone()),
                2.. => found.repeated.push(word.clone()),
                _ => {}
            }
        }
        found
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    lost: Vec<String>,
    back: Vec<String>,
    repeated: Vec<String>,
    conflicts: usize,
}

impl Room {
    fn enter(&mut self, mut line: Line) {
        let peers: Vec<_> = self
            .lines
            .iter()
            .filter(|line| !line.is_known_there)
            .map(peer)
            .collect();
        let own = peer(&line);
        line.down.push_back(Said::Control(ControlMessage::Welcome {
            client_id: Some(line.id.clone()),
            me: own.clone(),
            up_to: self.updates.last().map_or(0, |(number, _)| *number),
            peers,
        }));
        let states = self
            .compacted
            .iter()
            .map(|state| (FrameOp::SyncStep2, state));
        let updates = self
            .updates
            .iter()
            .map(|(_, update)| (FrameOp::Update, update));
        for (op, payload) in states.chain(updates) {
            line.down
                .push_back(Said::Frame(op, String::new(), payload.clone()));
        }
        line.down.push_back(Said::Control(ControlMessage::Synced));
        self.tell(
            &line.id,
            &Said::Control(ControlMessage::PeerJoined { peer: own }),
        );
        self.lines.push(line);
    }

    fn tell(&mut self, from: &str, said: &Said) {
        for line in &mut self.lines {
            if line.id != from && !line.is_known_there {
                line.down.push_back(said.clone());
            }
        }
    }

    fn take(&mut self, now: Instant) {
        for index in 0..self.lines.len() {
            let line = &mut self.lines[index];
            let id = line.id.clone();
            if line.is_known_there {
                continue;
            }
            if line.is_dead {
                if line.died.is_some_and(|died| died + SERVER_PATIENCE <= now) {
                    line.is_known_there = true;
                    self.tell(
                        &id,
                        &Said::Control(ControlMessage::PeerLeft {
                            client_id: id.clone(),
                        }),
                    );
                }
                continue;
            }
            if line.pinged + SERVER_PING <= now {
                line.pinged = now;
                line.down.push_back(Said::Control(ControlMessage::Ping));
            }
            while let Some(up) = self.lines[index].up.pop_front() {
                match up {
                    Up::Frame(op, payload) => {
                        if matches!(op, FrameOp::Update | FrameOp::SyncStep2) {
                            self.number += 1;
                            self.updates.push((self.number, payload.clone()));
                        }
                        self.tell(&id, &Said::Frame(op, id.clone(), payload));
                    }
                    Up::Compact(state, up_to) if up_to > 0 => {
                        self.compacted = Some(state);
                        self.updates.retain(|(number, _)| *number > up_to);
                    }
                    Up::Compact(..) => {}
                    Up::Close => {
                        self.lines[index].is_known_there = true;
                        let left = ControlMessage::PeerLeft {
                            client_id: id.clone(),
                        };
                        self.tell(&id, &Said::Control(left));
                        break;
                    }
                }
            }
        }
    }
}

fn simulate(seed: u64, steps: usize, is_shown: bool) -> Found {
    let mut simulation = Simulation::new(seed, is_shown);
    for _ in 0..steps {
        simulation.step();
    }
    simulation.finish();
    simulation.check()
}

/// Set `SYNC_ROOM_SEED` to follow one run, or `SYNC_ROOM_SEEDS` and `SYNC_ROOM_STEPS` for more or
/// longer ones. The connections break far more often than in use, so rarely something still comes
/// back or is there twice: the limits only tell the known rest from a fault.
#[test]
fn people_who_lose_each_other_keep_their_words() {
    let steps = env::var("SYNC_ROOM_STEPS").map_or(STEPS, |steps| steps.parse().unwrap());
    if let Ok(seed) = env::var(SEED) {
        log::set_logger(&Printer).unwrap();
        log::set_max_level(LevelFilter::Trace);
        eprintln!("{:?}", simulate(seed.parse().unwrap(), steps, true));
        return;
    }
    let seeds = env::var(COUNT).map_or(SEEDS, |count| count.parse().unwrap());
    let next = AtomicU64::new(0);
    let all = Mutex::new(Vec::new());
    let work = || {
        while let seed = next.fetch_add(1, Ordering::Relaxed)
            && seed < seeds
        {
            let found = catch_unwind(AssertUnwindSafe(|| simulate(seed, steps, false)))
                .unwrap_or_else(|_| panic!("{SEED}={seed}"));
            if found != Found::default() {
                println!("{SEED}={seed} {found:?}");
            }
            all.lock().unwrap().push(found);
        }
    };
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(work);
        }
    });
    let all = all.into_inner().unwrap();
    let count = |is_there: fn(&Found) -> bool| all.iter().filter(|found| is_there(found)).count();
    let lost = count(|found| !found.lost.is_empty());
    let repeated = count(|found| !found.repeated.is_empty());
    let back = count(|found| !found.back.is_empty());
    let conflicts = count(|found| found.conflicts > 0);
    println!("of {seeds}: {lost} lost, {back} back, {repeated} repeated, {conflicts} conflicts");
    let most = all.len() / 10;
    assert_eq!(lost, 0, "words are gone");
    assert!(repeated <= most, "words are there twice");
    assert!(back <= most, "deleted words are back");
}

/// Someone replaces a line alone while another person puts a letter into a word of it, and the word
/// with the letter was in another line before.
#[test]
fn a_line_that_looks_like_an_old_one_is_not_lost() {
    assert_eq!(simulate(428, 40, false).lost, [""; 0]);
}

/// A letter at the start of a line goes to another line, when both texts are joined. Then each text
/// lacks a version of the line that the other one still has.
#[test]
fn a_line_that_each_side_has_in_another_version_is_not_lost() {
    assert_eq!(simulate(2788, 40, false).lost, [""; 0]);
}
