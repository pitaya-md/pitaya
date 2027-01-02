use language::tr;
use std::{
    fs, io,
    io::Write,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, UNIX_EPOCH},
};

use markdown::{ClockTime, Date, Reminder, Repeat, RepeatUnit, Value};
use tempfile::NamedTempFile;
use xxhash_rust::xxh3::{Xxh3Default, xxh3_64};

use crate::{
    LinkSyntax, Note, Schedule, Snapshot,
    note::{BlockData, HeadingData, LinkData, Position, Slice, SubpathData, TaskData},
    snapshot::{ReadNote, Stamp},
};

const MAGIC: &[u8; 8] = b"pitayanx";
/// Raise this when the layout changes, or what the index reads from a note.
const VERSION: u32 = 2;
const CHECKSUM: usize = size_of::<u64>();
const NOTES_PER_BLOCK: usize = 512;
const DEEPEST_VALUE: usize = 128;
const MOST_READERS: usize = 4;

#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    #[error("{}", tr!("there is no saved notes index: {error}", error = .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("the saved notes index is damaged or from another version"))]
    Unusable,
}

/// Reads the notes that were saved, with their paths.
pub(crate) fn load(path: &Path) -> Result<Vec<(Box<str>, ReadNote)>, LoadError> {
    let bytes = fs::read(path)?;
    let blocks = open(&bytes).ok_or(LoadError::Unusable)?;
    let next = AtomicUsize::new(0);
    let read = || {
        let mut found = Vec::new();
        while let Some(block) = blocks.get(next.fetch_add(1, Ordering::Relaxed)) {
            found.extend(read_block(block)?);
        }
        Some(found)
    };
    let notes = thread::scope(|scope| {
        let readers = blocks.len().min(MOST_READERS);
        let others: Vec<_> = (1..readers).map(|_| scope.spawn(read)).collect();
        let mut notes = read()?;
        for other in others {
            notes.extend(other.join().ok()??);
        }
        Some(notes)
    });
    notes.ok_or(LoadError::Unusable)
}

/// The blocks of a file that is whole and has the right version.
fn open(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let rest = rest.strip_prefix(&VERSION.to_le_bytes())?;
    let (mut payload, checksum) = rest.split_last_chunk::<CHECKSUM>()?;
    if xxh3_64(payload) != u64::from_le_bytes(*checksum) {
        return None;
    }
    let mut blocks = Vec::new();
    while !payload.is_empty() {
        let (length, rest) = payload.split_first_chunk()?;
        let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
        let (block, rest) = rest.split_at_checked(length)?;
        blocks.push(block);
        payload = rest;
    }
    Some(blocks)
}

/// Replaces the file in one step, so that a crash leaves the old one or the new one.
pub(crate) fn save(snapshot: &Snapshot, path: &Path) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    vault::create_config_folder(folder)?;
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(MAGIC)?;
    file.write_all(&VERSION.to_le_bytes())?;
    let mut hasher = Xxh3Default::new();
    let mut files = snapshot.files.iter().flatten().filter_map(|file| {
        let read = file.note.as_ref()?;
        Some((file.path.as_str(), read))
    });
    let mut block = Vec::new();
    loop {
        block.clear();
        block.extend([0; size_of::<u64>()]);
        for (path, read) in files.by_ref().take(NOTES_PER_BLOCK) {
            Writer(&mut block).note(path, read);
        }
        let length = block.len() - size_of::<u64>();
        if length == 0 {
            break;
        }
        block[..size_of::<u64>()].copy_from_slice(&(length as u64).to_le_bytes());
        hasher.update(&block);
        file.write_all(&block)?;
    }
    file.write_all(&hasher.digest().to_le_bytes())?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn read_block(bytes: &[u8]) -> Option<Vec<(Box<str>, ReadNote)>> {
    let mut reader = Reader { bytes, kept: "" };
    let mut notes = Vec::with_capacity(NOTES_PER_BLOCK);
    while !reader.bytes.is_empty() {
        notes.push(reader.note()?);
    }
    Some(notes)
}

struct Writer<'a>(&'a mut Vec<u8>);

impl Writer<'_> {
    fn number(&mut self, value: impl Into<u64>) {
        let mut value = value.into();
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.0.extend_from_slice(text.as_bytes());
    }

    fn slice(&mut self, slice: Slice) {
        self.number(slice.start);
        self.number(slice.end - slice.start);
    }

    fn position(&mut self, position: Position) {
        self.number(position.line);
        self.number(position.start);
        self.number(position.end - position.start);
    }

    fn list<T>(&mut self, items: &[T], write: impl Fn(&mut Self, &T)) {
        self.number(items.len() as u64);
        for item in items {
            write(self, item);
        }
    }

    fn option<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T)) {
        self.number(value.is_some());
        if let Some(value) = value {
            write(self, value);
        }
    }

    fn note(&mut self, path: &str, read: &ReadNote) {
        let ReadNote { note, stamp } = read;
        self.text(path);
        self.number(stamp.size);
        let (is_after, distance) = match stamp.modified.duration_since(UNIX_EPOCH) {
            Ok(distance) => (true, distance),
            Err(error) => (false, error.duration()),
        };
        self.number(is_after);
        self.number(distance.as_secs());
        self.number(distance.subsec_nanos());
        self.text(&note.text);
        self.list(&note.links, |to, link| {
            to.number(match link.syntax {
                LinkSyntax::Wiki => 0u8,
                LinkSyntax::Markdown => 1,
                LinkSyntax::Definition => 2,
                LinkSyntax::Card => 3,
            });
            to.number(link.is_embed);
            to.option(link.property, Self::slice);
            to.slice(link.target);
            to.option(link.subpath, |to, subpath| {
                let (is_block, text) = match subpath {
                    SubpathData::Heading(text) => (false, text),
                    SubpathData::Block(id) => (true, id),
                };
                to.number(is_block);
                to.slice(text);
            });
            to.option(link.alias, Self::slice);
            to.slice(link.passage);
            to.position(link.position);
        });
        self.list(&note.headings, |to, heading| {
            to.number(heading.level);
            to.slice(heading.text);
            to.position(heading.position);
        });
        self.list(&note.blocks, |to, block| {
            to.slice(block.id);
            to.slice(block.passage);
            to.position(block.position);
        });
        self.list(&note.tasks, |to, task| {
            to.slice(task.source);
            to.slice(task.title);
            to.number(task.is_done);
            to.schedule(&task.schedule);
            to.position(task.position);
        });
        self.list(&note.tags, |to, tag| to.slice(*tag));
        self.list(&note.aliases, |to, alias| to.slice(*alias));
        self.list(&note.mentions, |to, name| to.slice(*name));
        self.slice(note.excerpt);
        self.number(note.properties.len() as u64);
        for (key, value) in note.properties.iter() {
            self.text(key);
            self.value(value);
        }
    }

    fn schedule(&mut self, schedule: &Schedule) {
        self.option(schedule.due, Self::date);
        self.option(schedule.time, Self::time);
        self.option(schedule.reminder, |to, reminder| {
            to.option(reminder.date, Self::date);
            to.time(reminder.time);
        });
        self.option(schedule.repeat, |to, repeat| {
            to.number(match repeat.unit {
                RepeatUnit::Day => 0u8,
                RepeatUnit::Week => 1,
                RepeatUnit::Month => 2,
                RepeatUnit::Year => 3,
            });
            to.number(repeat.interval);
            to.option(repeat.day_of_month, Self::number);
            to.number(repeat.when_done);
        });
        self.option(schedule.done, Self::date);
    }

    fn date(&mut self, date: Date) {
        self.number(date.year());
        self.number(date.month());
        self.number(date.day());
    }

    fn time(&mut self, time: ClockTime) {
        self.number(time.hour());
        self.number(time.minute());
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Null => self.number(0u8),
            Value::Bool(value) => {
                self.number(1u8);
                self.number(*value);
            }
            Value::Integer(number) => {
                self.number(2u8);
                self.0.extend(number.to_le_bytes());
            }
            Value::Float(number) => {
                self.number(3u8);
                self.0.extend(number.to_le_bytes());
            }
            Value::String(text) => {
                self.number(4u8);
                self.text(text);
            }
            Value::List(items) => {
                self.number(5u8);
                self.list(items, |to, item| to.value(item));
            }
            Value::Map(entries) => {
                self.number(6u8);
                self.list(entries, |to, (key, value)| {
                    to.text(key);
                    to.value(value);
                });
            }
        }
    }
}

/// Reads what [`Writer`] wrote. Anything else gives `None`, never a note that cannot be used.
struct Reader<'a> {
    bytes: &'a [u8],
    /// The text of the note, which the slices point into.
    kept: &'a str,
}

impl<'a> Reader<'a> {
    fn number<T: TryFrom<u64>>(&mut self) -> Option<T> {
        let mut value = 0;
        for shift in (0..u64::BITS).step_by(7) {
            let (byte, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if *byte < 0x80 {
                return T::try_from(value).ok();
            }
        }
        None
    }

    fn flag(&mut self) -> Option<bool> {
        match self.number::<u8>()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = self.number()?;
        let (text, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        str::from_utf8(text).ok()
    }

    fn slice(&mut self) -> Option<Slice> {
        let start: u32 = self.number()?;
        let end = start.checked_add(self.number()?)?;
        self.kept.get(start as usize..end as usize)?;
        Some(Slice { start, end })
    }

    fn position(&mut self) -> Option<Position> {
        let line = self.number()?;
        let start: u32 = self.number()?;
        let end = start.checked_add(self.number()?)?;
        Some(Position { line, start, end })
    }

    fn list<T, C: FromIterator<T>>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<C> {
        let count: usize = self.number()?;
        (0..count).map(|_| read(self)).collect()
    }

    fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        if self.flag()? {
            read(self).map(Some)
        } else {
            Some(None)
        }
    }

    fn note(&mut self) -> Option<(Box<str>, ReadNote)> {
        let path = self.text()?.into();
        let size = self.number()?;
        let is_after = self.flag()?;
        let seconds = self.number()?;
        let nanoseconds = self.number().filter(|part| *part < 1_000_000_000)?;
        let distance = Duration::new(seconds, nanoseconds);
        let modified = if is_after {
            UNIX_EPOCH.checked_add(distance)?
        } else {
            UNIX_EPOCH.checked_sub(distance)?
        };
        self.kept = self.text()?;
        let note = Note {
            text: self.kept.into(),
            links: self.list(Self::link)?,
            headings: self.list(|from| {
                Some(HeadingData {
                    level: from.number()?,
                    text: from.slice()?,
                    position: from.position()?,
                })
            })?,
            blocks: self.list(|from| {
                Some(BlockData {
                    id: from.slice()?,
                    passage: from.slice()?,
                    position: from.position()?,
                })
            })?,
            tasks: self.list(|from| {
                Some(TaskData {
                    source: from.slice()?,
                    title: from.slice()?,
                    is_done: from.flag()?,
                    schedule: from.schedule()?,
                    position: from.position()?,
                })
            })?,
            tags: self.list(Self::slice)?,
            aliases: self.list(Self::slice)?,
            mentions: self.list(Self::slice)?,
            excerpt: self.slice()?,
            properties: self.list(|from| Some((from.text()?.to_owned(), from.value(0)?)))?,
        };
        let stamp = Stamp { size, modified };
        Some((
            path,
            ReadNote {
                note: note.into(),
                stamp,
            },
        ))
    }

    fn link(&mut self) -> Option<LinkData> {
        Some(LinkData {
            syntax: match self.number::<u8>()? {
                0 => LinkSyntax::Wiki,
                1 => LinkSyntax::Markdown,
                2 => LinkSyntax::Definition,
                3 => LinkSyntax::Card,
                _ => return None,
            },
            is_embed: self.flag()?,
            property: self.option(Self::slice)?,
            target: self.slice()?,
            subpath: self.option(|from| {
                let is_block = from.flag()?;
                let text = from.slice()?;
                Some(if is_block {
                    SubpathData::Block(text)
                } else {
                    SubpathData::Heading(text)
                })
            })?,
            alias: self.option(Self::slice)?,
            passage: self.slice()?,
            position: self.position()?,
        })
    }

    fn schedule(&mut self) -> Option<Schedule> {
        Some(Schedule {
            due: self.option(Self::date)?,
            time: self.option(Self::time)?,
            reminder: self.option(|from| {
                Some(Reminder {
                    date: from.option(Self::date)?,
                    time: from.time()?,
                })
            })?,
            repeat: self.option(|from| {
                Some(Repeat {
                    unit: match from.number::<u8>()? {
                        0 => RepeatUnit::Day,
                        1 => RepeatUnit::Week,
                        2 => RepeatUnit::Month,
                        3 => RepeatUnit::Year,
                        _ => return None,
                    },
                    interval: from.number()?,
                    day_of_month: from.option(Self::number)?,
                    when_done: from.flag()?,
                })
            })?,
            done: self.option(Self::date)?,
        })
    }

    fn date(&mut self) -> Option<Date> {
        Date::new(self.number()?, self.number()?, self.number()?)
    }

    fn time(&mut self) -> Option<ClockTime> {
        ClockTime::new(self.number()?, self.number()?)
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEEPEST_VALUE {
            return None;
        }
        Some(match self.number::<u8>()? {
            0 => Value::Null,
            1 => Value::Bool(self.flag()?),
            2 => Value::Integer(i64::from_le_bytes(self.array()?)),
            3 => Value::Float(f64::from_le_bytes(self.array()?)),
            4 => Value::String(self.text()?.to_owned()),
            5 => Value::List(self.list(|from| from.value(depth + 1))?),
            6 => Value::Map(
                self.list(|from| Some((from.text()?.to_owned(), from.value(depth + 1)?)))?,
            ),
            _ => return None,
        })
    }

    fn array<const LENGTH: usize>(&mut self) -> Option<[u8; LENGTH]> {
        let (array, rest) = self.bytes.split_first_chunk()?;
        self.bytes = rest;
        Some(*array)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use vault::VaultPath;

    use super::*;
    use crate::extract::read_note;

    const SOURCE: &str = "---\naliases: [A]\nnested: {a: [1, 2.5, true, null]}\n---\n# One\n\
        [[Two#Part|text]] ![x](a%20b.md#^id) #tag @[[Ada]] ^here\n\
        - [ ] Do 📅 2026-10-01 09:00 ⏰ 2026-09-30 08:00 🔁 every 2 months on the 3rd when done\n";

    fn saved(folder: &Path) -> Vec<u8> {
        let mut snapshot = Snapshot::new().unwrap();
        for (path, modified) in [
            ("One.md", UNIX_EPOCH - Duration::new(3, 5)),
            ("Two.md", UNIX_EPOCH + Duration::new(1, 2)),
        ] {
            let id = snapshot.add_file(&VaultPath::parse(path).unwrap());
            let note = ReadNote {
                note: read_note(SOURCE).unwrap().into(),
                stamp: Stamp { size: 9, modified },
            };
            snapshot.set_note(id, Some(note));
        }
        let path = folder.join("cache/notes.index");
        save(&snapshot, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), 2);
        for (path, read) in loaded {
            let id = snapshot.id(&VaultPath::parse(&path).unwrap()).unwrap();
            let kept = snapshot.file(id).unwrap().note.as_ref().unwrap();
            assert_eq!((&read.note, read.stamp), (&kept.note, kept.stamp));
        }
        fs::read(&path).unwrap()
    }

    /// Uses every slice, so that one outside the text would panic.
    fn use_note(note: &Note) {
        let _ = (note.links().count(), note.headings().count());
        let _ = (note.blocks().count(), note.tasks().count());
        let _ = (note.tags().count(), note.aliases().count());
        let _ = (note.mentions().count(), note.find_heading("One"));
        let _ = note.excerpt().len();
    }

    #[test]
    fn a_file_that_is_not_whole_is_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let bytes = saved(folder.path());
        let path = folder.path().join("damaged");
        let mut version = bytes.clone();
        version[MAGIC.len()] ^= 1;
        for damaged in [&bytes[..bytes.len() - 1], &bytes[..9], &[], &version] {
            fs::write(&path, damaged).unwrap();
            assert!(matches!(load(&path), Err(LoadError::Unusable)));
        }
        let missing = load(&folder.path().join("missing"));
        assert!(matches!(missing, Err(LoadError::Io(_))));
    }

    proptest! {
        #[test]
        fn damage_with_a_valid_checksum_never_panics(
            edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..6),
        ) {
            let folder = tempfile::tempdir().unwrap();
            let bytes = saved(folder.path());
            let header = MAGIC.len() + size_of::<u32>();
            let mut payload = bytes[header..bytes.len() - CHECKSUM].to_vec();
            for (place, value) in edits {
                let place = place.index(payload.len());
                payload[place] = value;
            }
            let mut damaged = bytes[..header].to_vec();
            damaged.extend(&payload);
            damaged.extend(xxh3_64(&payload).to_le_bytes());
            let path = folder.path().join("damaged");
            fs::write(&path, damaged).unwrap();
            for (_, read) in load(&path).unwrap_or_default() {
                use_note(&read.note);
            }
        }
    }
}
