use language::tr;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
};

use tempfile::NamedTempFile;
use xxhash_rust::xxh3::Xxh3Default;

use crate::{
    codec::{Reader, write_text, write_varint},
    document::{Modified, Note},
    index::Index,
    segment::{Dictionary, FIELDS, FieldLengths, PostingStore, Segment, SegmentView},
    snapshot::Snapshot,
};

const MAGIC: &[u8; 8] = b"pitayasx";
/// Raise this when the layout, the tokenizer or the folding changes.
const VERSION: u32 = 2;
const HEADER_LENGTH: usize = MAGIC.len() + size_of::<u32>();
const CHECKSUM_LENGTH: usize = size_of::<u64>();

/// Why a saved index cannot be used. In every case, start from an empty index.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("{}", tr!("could not read the search index"))]
    Io(#[from] io::Error),
    #[error("the search index has format {found}, expected {VERSION}")]
    Version { found: u32 },
    #[error("{}", tr!("the search index is damaged"))]
    Corrupt,
}

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("could not write the search index"))]
pub struct SaveError(#[from] io::Error);

impl Index {
    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let mut input = HashedInput::open(path)?;
        let mut parts = Vec::new();
        for _ in 0..input.read_length()? {
            let head = input.read_block()?;
            let postings = input.read_block()?;
            parts.push((head, postings));
        }
        input.finish()?;
        parts
            .into_iter()
            .map(|(head, postings)| read_segment(&head, postings))
            .collect::<Option<_>>()
            .and_then(Self::from_segments)
            .ok_or(LoadError::Corrupt)
    }
}

impl Snapshot {
    /// Replaces the file in one step, so a crash leaves the old index or the new one.
    /// Creates its folder, but not the one above, which is gone when the vault was moved.
    pub fn save(&self, path: &Path) -> Result<(), SaveError> {
        let folder = path.parent().unwrap_or(Path::new("."));
        match std::fs::create_dir(folder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        let mut file = NamedTempFile::new_in(folder)?;
        file.write_all(MAGIC)?;
        file.write_all(&VERSION.to_le_bytes())?;
        let mut output = HashedOutput {
            file: file.as_file_mut(),
            hasher: Xxh3Default::new(),
        };
        output.write(&(self.segments().len() as u64).to_le_bytes())?;
        for view in self.segments() {
            output.write_block(&encode_head(view))?;
            output.write_block(&view.segment.postings.bytes)?;
        }
        let checksum = output.hasher.digest();
        file.write_all(&checksum.to_le_bytes())?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}

struct HashedOutput<'a> {
    file: &'a mut File,
    hasher: Xxh3Default,
}

impl HashedOutput<'_> {
    fn write_block(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write(&(bytes.len() as u64).to_le_bytes())?;
        self.write(bytes)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.hasher.update(bytes);
        self.file.write_all(bytes)
    }
}

struct HashedInput {
    file: File,
    hasher: Xxh3Default,
    /// Bytes before the checksum that are still unread. No block may claim more.
    remaining: u64,
}

impl HashedInput {
    fn open(path: &Path) -> Result<Self, LoadError> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let remaining = length
            .checked_sub((HEADER_LENGTH + CHECKSUM_LENGTH) as u64)
            .ok_or(LoadError::Corrupt)?;
        let mut magic = [0; MAGIC.len()];
        file.read_exact(&mut magic)?;
        if magic != *MAGIC {
            return Err(LoadError::Corrupt);
        }
        let mut version = [0; size_of::<u32>()];
        file.read_exact(&mut version)?;
        let version = u32::from_le_bytes(version);
        if version != VERSION {
            return Err(LoadError::Version { found: version });
        }
        Ok(Self {
            file,
            hasher: Xxh3Default::new(),
            remaining,
        })
    }

    fn read_length(&mut self) -> Result<u64, LoadError> {
        let bytes = self.read(size_of::<u64>() as u64)?;
        let bytes = bytes.try_into().map_err(|_| LoadError::Corrupt)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn read_block(&mut self) -> Result<Vec<u8>, LoadError> {
        let length = self.read_length()?;
        self.read(length)
    }

    fn read(&mut self, length: u64) -> Result<Vec<u8>, LoadError> {
        self.remaining = self
            .remaining
            .checked_sub(length)
            .ok_or(LoadError::Corrupt)?;
        let mut bytes = vec![0; usize::try_from(length).map_err(|_| LoadError::Corrupt)?];
        self.file.read_exact(&mut bytes)?;
        self.hasher.update(&bytes);
        Ok(bytes)
    }

    fn finish(mut self) -> Result<(), LoadError> {
        let mut checksum = [0; CHECKSUM_LENGTH];
        self.file.read_exact(&mut checksum)?;
        if self.remaining == 0 && self.hasher.digest() == u64::from_le_bytes(checksum) {
            Ok(())
        } else {
            Err(LoadError::Corrupt)
        }
    }
}

fn encode_head(view: &SegmentView) -> Vec<u8> {
    let segment = &view.segment;
    let mut head = Vec::new();
    let bytes = &mut head;
    write_varint(bytes, segment.notes.len() as u64);
    for (note, lengths) in segment.notes.iter().zip(&segment.lengths) {
        write_text(bytes, &note.id);
        write_text(bytes, note.title());
        write_text(bytes, &note.path);
        write_varint(bytes, note.tags().count() as u64);
        for tag in note.tags() {
            write_text(bytes, tag);
        }
        write_varint(bytes, Modified::from(note.modified).0);
        for length in lengths {
            write_varint(bytes, u64::from(*length));
        }
    }
    for word in &*view.removed {
        bytes.extend(word.to_le_bytes());
    }
    write_text(bytes, &segment.terms.text);
    write_varint(bytes, segment.terms.ends.len() as u64);
    write_ends(bytes, segment.terms.ends.iter().map(|end| u64::from(*end)));
    write_ends(bytes, segment.postings.ends.iter().copied());
    head
}

fn read_segment(head: &[u8], postings: Vec<u8>) -> Option<SegmentView> {
    let reader = &mut Reader::new(head);
    let count: usize = reader.number()?;
    let mut notes = Vec::new();
    let mut lengths = Vec::new();
    for _ in 0..count {
        let (note, note_lengths) = read_note(reader)?;
        notes.push(Arc::new(note));
        lengths.push(note_lengths);
    }
    let (removed, _) = reader
        .take(count.div_ceil(64) * size_of::<u64>())?
        .as_chunks();
    let removed: Vec<u64> = removed.iter().copied().map(u64::from_le_bytes).collect();
    let text = reader.text()?.to_owned();
    let term_count = reader.number()?;
    let ends = read_ends(reader, term_count, text.len())?;
    let terms = Dictionary::new(text, ends)?;
    let postings = PostingStore {
        ends: read_ends(reader, term_count, postings.len())?,
        bytes: postings,
    };
    // Each word takes at least one byte and leaves at most one gap. Searches size buffers by length.
    let longest = 2 * postings.bytes.len() as u64;
    let has_sound_lengths = (0..FIELDS).all(|field| {
        let lengths = lengths.iter().map(|lengths| u64::from(lengths[field]));
        lengths.sum::<u64>() <= longest
    });
    if !reader.is_empty() || !has_sound_lengths {
        return None;
    }
    let gone: usize = removed.iter().map(|word| word.count_ones() as usize).sum();
    Some(SegmentView {
        live: count.checked_sub(gone)?,
        removed: Arc::new(removed),
        segment: Arc::new(Segment {
            notes,
            lengths,
            terms,
            postings,
        }),
    })
}

fn read_note(reader: &mut Reader<'_>) -> Option<(Note, FieldLengths)> {
    let id = reader.text()?;
    let title = reader.text()?;
    let path = reader.text()?;
    let tag_count: usize = reader.number()?;
    let tags = (0..tag_count)
        .map(|_| reader.text())
        .collect::<Option<Vec<_>>>()?;
    let modified = Modified(reader.varint()?);
    let mut lengths = FieldLengths::default();
    for length in &mut lengths {
        *length = reader.number()?;
    }
    Some((
        Note::new(id, title, path, &tags.join("\n"), modified),
        lengths,
    ))
}

fn write_ends(bytes: &mut Vec<u8>, ends: impl Iterator<Item = u64>) {
    let mut last = 0;
    for end in ends {
        write_varint(bytes, end - last);
        last = end;
    }
}

/// `None` unless the ends stop exactly at `total`.
fn read_ends<T: TryFrom<u64>>(
    reader: &mut Reader<'_>,
    count: usize,
    total: usize,
) -> Option<Vec<T>> {
    let mut ends = Vec::new();
    let mut last = 0u64;
    for _ in 0..count {
        last = last.checked_add(reader.varint()?)?;
        ends.push(T::try_from(last).ok()?);
    }
    (last == total as u64).then_some(ends)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use xxhash_rust::xxh3::xxh3_64;

    use super::{CHECKSUM_LENGTH, MAGIC, VERSION};
    use crate::{CancelToken, Document, Index, LoadError, Query};

    fn sealed(payload: &[u8]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(VERSION.to_le_bytes());
        bytes.extend(payload);
        bytes.extend(xxh3_64(payload).to_le_bytes());
        bytes
    }

    fn saved_payload() -> Vec<u8> {
        let mut index = Index::new();
        index.insert((0..6).map(|number| Document {
            id: format!("{number}.md"),
            title: format!("Note {number}"),
            path: format!("{number}.md"),
            body: "alpha beta gamma alpha".to_owned(),
            tags: vec!["tag".to_owned()],
            properties: Vec::new(),
            modified: std::time::UNIX_EPOCH,
        }));
        index.remove("3.md");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index");
        index.snapshot().save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        bytes[MAGIC.len() + 4..bytes.len() - CHECKSUM_LENGTH].to_vec()
    }

    proptest! {
        #[test]
        fn a_damaged_payload_with_a_valid_checksum_never_panics(
            edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8),
        ) {
            let mut payload = saved_payload();
            for (position, value) in edits {
                let position = position.index(payload.len());
                payload[position] = value;
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("index");
            std::fs::write(&path, sealed(&payload)).unwrap();
            match Index::load(&path) {
                Ok(mut index) => {
                    for raw in ["alpha", "\"alpha beta\"", "a", "gamna", "tag:tag"] {
                        let query = Query::parse(raw);
                        let _ = index.snapshot().search(&query, 10, &CancelToken::new());
                    }
                    index.remove("1.md");
                    index.remove("2.md");
                    index.remove("4.md");
                }
                Err(error) => prop_assert!(matches!(error, LoadError::Corrupt)),
            }
        }
    }
}
