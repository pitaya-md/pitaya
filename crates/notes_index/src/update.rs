use std::{collections::BTreeSet, sync::Arc};

use imbl::OrdMap;
use vault::VaultPath;

use crate::{
    Note,
    file_ids::FileIds,
    index::{is_canvas, is_indexed},
    snapshot::{File, FileId, ReadNote, Snapshot, TagViews},
    target::{self, FileName, Target, property_key},
};

/// The keys under which a note is found.
#[derive(Default)]
struct Keys<'a> {
    links: BTreeSet<Target>,
    tags: BTreeSet<&'a str>,
    properties: BTreeSet<Arc<str>>,
    mentions: BTreeSet<&'a str>,
    has_tasks: bool,
}

impl<'a> Keys<'a> {
    fn of(file: &'a File) -> Self {
        let Some(note) = file.note() else {
            return Self::default();
        };
        Self {
            links: targets(note, &file.path).collect(),
            tags: note.tags().collect(),
            properties: note.properties().keys().map(property_key).collect(),
            mentions: note.mentions().collect(),
            has_tasks: !note.tasks.is_empty(),
        }
    }
}

/// The path of a file after `from`, which is the file or a folder around it, became `to`.
pub(crate) fn moved(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
    let rest = path.as_str().strip_prefix(from.as_str())?;
    if rest.is_empty() {
        return Some(to.clone());
    }
    to.resolve(rest.strip_prefix('/')?).ok()
}

fn targets(note: &Note, path: &VaultPath) -> impl Iterator<Item = Target> {
    note.links()
        .filter_map(|link| Target::of(link.syntax, link.target, path))
}

/// Changes what the index knows. Each one does work for the files and keys that it concerns,
/// and other clones of the snapshot do not see it.
impl Snapshot {
    /// Adds a file that no note was read from yet. Does nothing for a known path.
    pub(crate) fn add_file(&mut self, path: &VaultPath) -> FileId {
        if let Some(id) = self.id(path) {
            return id;
        }
        let id = self.free.pop_back().unwrap_or_else(|| {
            self.files.push_back(None);
            FileId(self.files.len() as u32 - 1)
        });
        self.place(id, path.clone(), None);
        id
    }

    /// Adds a file under an id that this snapshot does not use.
    pub(crate) fn add_file_as(&mut self, id: FileId, path: &VaultPath) {
        while self.files.len() <= id.0 as usize {
            self.files.push_back(None);
        }
        self.place(id, path.clone(), None);
    }

    pub(crate) fn remove_file(&mut self, id: FileId) {
        if let Some(file) = self.displace(id) {
            self.update_keys(id, &Keys::of(&file), &Keys::default());
            self.free.push_back(id);
        }
    }

    pub(crate) fn move_file(&mut self, id: FileId, to: &VaultPath) {
        if let Some(other) = self.id(to).filter(|other| *other != id) {
            self.remove_file(other);
        }
        let Some(file) = self.displace(id) else {
            return;
        };
        let note = file.note.clone();
        let note = note.filter(|_| is_indexed(to) && is_canvas(to) == is_canvas(&file.path));
        let moved = self.place(id, to.clone(), note);
        self.update_keys(id, &Keys::of(&file), &Keys::of(&moved));
    }

    /// Moves a file, or everything in a folder. Returns how many files that were.
    pub(crate) fn move_files(&mut self, from: &VaultPath, to: &VaultPath) -> usize {
        let files = self.files_within(from);
        for (path, id) in &files {
            if let Some(to) = moved(path, from, to) {
                self.move_file(*id, &to);
            }
        }
        files.len()
    }

    pub(crate) fn set_note(&mut self, id: FileId, note: Option<ReadNote>) {
        let Some(old) = self.file(id).cloned() else {
            return;
        };
        let new = Arc::new(File {
            path: old.path.clone(),
            key: old.key.clone(),
            note,
        });
        self.files.set(id.0 as usize, Some(new.clone()));
        self.update_keys(id, &Keys::of(&old), &Keys::of(&new));
        let aliases = |file: &File| {
            let note = file.note()?;
            Some(note.aliases().map(str::to_owned).collect::<Vec<_>>())
        };
        if aliases(&old).unwrap_or_default() != aliases(&new).unwrap_or_default() {
            self.note_names.touch(id);
        }
    }

    fn place(&mut self, id: FileId, path: VaultPath, note: Option<ReadNote>) -> Arc<File> {
        let file = Arc::new(File {
            key: target::key(path.as_str()),
            path,
            note,
        });
        self.files.set(id.0 as usize, Some(file.clone()));
        self.paths.insert(file.path.clone(), id);
        self.note_names.touch(id);
        if can_be_linked(&file) {
            let mut files = self.names.remove(file.name()).unwrap_or_default();
            let position = files.partition_point(|other| {
                self.file(*other)
                    .is_some_and(|other| self.preference(other, &file).is_lt())
            });
            files.insert(position, id);
            self.names.insert(FileName::of(&file.key), files);
        }
        file
    }

    /// Takes a file out of the tree and leaves the keys of its note.
    fn displace(&mut self, id: FileId) -> Option<Arc<File>> {
        let file = self.files.get_mut(id.0 as usize)?.take()?;
        self.paths.remove(&file.path);
        self.note_names.touch(id);
        if let Some(mut files) = self.names.remove(file.name()) {
            files.remove(id);
            if let Some(first) = files.first().and_then(|first| self.file(*first)) {
                let name = FileName::of(&first.key);
                self.names.insert(name, files);
            }
        }
        Some(file)
    }

    fn update_keys(&mut self, id: FileId, old: &Keys<'_>, new: &Keys<'_>) {
        update(&mut self.links, id, &old.links, &new.links, Target::clone);
        let to_arc = |key: &&str| Arc::from(*key);
        update(&mut self.tags, id, &old.tags, &new.tags, to_arc);
        update(&mut self.mentions, id, &old.mentions, &new.mentions, to_arc);
        update(
            &mut self.properties,
            id,
            &old.properties,
            &new.properties,
            Arc::clone,
        );
        if old.tags != new.tags {
            self.tag_views = Arc::new(TagViews::default());
        }
        match (old.has_tasks, new.has_tasks) {
            (false, true) => _ = self.with_tasks.insert(id),
            (true, false) => _ = self.with_tasks.remove(&id),
            _ => {}
        }
    }
}

/// `[[LICENSE]]` means a note that does not exist, even next to a file with that name.
fn can_be_linked(file: &File) -> bool {
    file.path.split_extension().1.is_some()
}

fn update<K: Ord + Clone, Q: Ord>(
    map: &mut OrdMap<K, FileIds>,
    id: FileId,
    old: &BTreeSet<Q>,
    new: &BTreeSet<Q>,
    to_key: impl Fn(&Q) -> K,
) {
    for key in old.difference(new).map(&to_key) {
        let is_empty = map.get_mut(&key).is_some_and(|ids| {
            ids.remove(id);
            ids.is_empty()
        });
        if is_empty {
            map.remove(&key);
        }
    }
    for key in new.difference(old).map(&to_key) {
        let ids = map.entry(key).or_default();
        if let Err(position) = ids.binary_search(&id) {
            ids.insert(position, id);
        }
    }
}
