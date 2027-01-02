#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs::{self, File},
    io::Write,
    sync::Arc,
};

use bear::{Finding, Source, SourceError, import};
use import::{Import, Progress, Record, Target};
use notes_index::Index;
use pretty_assertions::assert_eq;
use tempfile::TempDir;
use vault::{Vault, VaultPath};
use zip::write::{SimpleFileOptions, ZipWriter};

struct Place {
    folder: TempDir,
    vault: Vault,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        Self { folder, vault }
    }

    fn source(&self, files: &[(&str, &str)]) -> Result<Source, SourceError> {
        let location = self.folder.path().join(".Bear.bear2bk");
        let mut writer = ZipWriter::new(File::create(&location).unwrap());
        for (path, text) in files {
            writer
                .start_file(*path, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        Source::read(&location)
    }

    fn import(&self, source: &Source) -> Import {
        let snapshot = self.vault.snapshot();
        let mut index = Index::open(self.vault.clone(), &snapshot).unwrap();
        while index.read_batch() {}
        let record = self.folder.path().join(".pitaya/record.jsonl");
        let target = Target {
            vault: self.vault.clone(),
            index: index.snapshot(),
            folder: VaultPath::parse("Bear").unwrap(),
            record: Record::read(&record, "").unwrap(),
            progress: Arc::new(Progress::default()),
        };
        import(source, &target).unwrap()
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join("Bear").join(path)).unwrap()
    }
}

fn info(id: &str, more: &str) -> String {
    format!(
        "{{\"version\": 2, \"net.shinyfrog.bear\": {{\"uniqueIdentifier\": \"{id}\", \
         \"creationDate\": \"2024-01-01T12:00:00Z\", \
         \"modificationDate\": \"2024-01-02T12:00:00Z\"{more}}}}}"
    )
}

#[test]
fn a_backup_comes_with_files_tags_links_and_dates() {
    let text = "# Trip: Oslo\n\n#travel/north #big plan# and #one and #two\n\
        ~under~ ~~gone~~ ==🟢bright== `#no tag#`\n\
        ![](assets/sea%20blue.png)<!-- {\"width\":300} -->\n\
        [a.pdf](assets/a.pdf)<!-- {\"embed\":\"true\"} --> [b](assets/b.pdf)\n\
        [[Old/Part]] [[old|that]] [[/Here]] [[Gone]] [[And\\/Or]]\n\
        [open](bear://x-callback-url/open-note?id=ID-2)\n\
        - [ ] Buy\n```\n#a b# [[Old]]\n```\n";
    let (first, old) = (
        info("ID-1", ", \"pinned\": 1"),
        info("ID-2", ", \"archived\": 1"),
    );
    let (trash, other) = (info("ID-3", ", \"trashed\": 1"), info("ID-4", ""));
    let files = [
        ("Backup/Trip.textbundle/info.json", &*first),
        ("Backup/Trip.textbundle/text.markdown", text),
        ("Backup/Trip.textbundle/assets/sea blue.png", "png"),
        ("Backup/Trip.textbundle/assets/a.pdf", "pdf"),
        ("Backup/Old.textbundle/info.json", &*old),
        ("Backup/Old.textbundle/text.markdown", "# Old\n## Part\nx"),
        ("Backup/Trash.textbundle/info.json", &*trash),
        ("Backup/Trash.textbundle/text.markdown", "# Trash"),
        ("Backup/And.textbundle/info.json", &*other),
        ("Backup/And.textbundle/text.markdown", "And/Or"),
        ("Backup/Locked.textbundle/info.json", "{}"),
    ];
    let place = Place::new();
    let source = place.source(&files).unwrap();
    assert_eq!((source.note_count(), source.attachment_count()), (3, 2));
    let first = place.import(&source);
    assert_eq!((first.notes, first.attachments), (3, 2));
    assert_eq!(first.left_out.len(), 1);
    assert_eq!(
        place.read("Trip - Oslo.md"),
        "---\naliases:\n  - \"Trip: Oslo\"\ncreated: 2024-01-01\nupdated: 2024-01-02\n---\n\
         #travel/north #big-plan and #one and #two\n\
         <u>under</u> ~~gone~~ ==🟢bright== `#no tag#`\n\
         ![[sea blue.png|300]]\n\
         ![[a.pdf]] [b](assets/b.pdf)\n\
         [[Old#Part|Part]] [[Old|that]] [[#Here|Here]] [[Gone]] [[And-Or|And/Or]]\n\
         [[Old|open]]\n\
         - [ ] Buy\n```\n#a b# [[Old]]\n```\n"
    );
    assert!(place.read("Archive/Old.md").ends_with("---\n## Part\nx"));
    let mut findings: Vec<_> = first.findings.iter().map(|(text, ..)| text).collect();
    findings.sort_unstable();
    let mut expected = [
        Finding::Trashed,
        Finding::Archived,
        Finding::Pinned,
        Finding::Tag,
        Finding::LostLink,
        Finding::MissingFile,
    ]
    .map(Finding::text);
    expected.sort_unstable();
    assert_eq!(findings, expected);

    let again = place.import(&place.source(&files).unwrap());
    assert_eq!((again.notes, again.attachments, again.here), (0, 0, 5));
}

#[test]
fn names_stay_in_the_folder_and_other_archives_are_refused() {
    let place = Place::new();
    let source = place.source(&[
        ("../../out.textbundle/text.md", "a"),
        ("x.textbundle/text.md", "# ../../.pitaya/app"),
        ("x.textbundle/assets/../../a.png", "a"),
        ("x.textbundle/assets/CON", "a"),
    ]);
    let came = place.import(&source.unwrap());
    assert_eq!(
        (came.notes, came.attachments, came.left_out.len()),
        (1, 1, 2)
    );
    let names = place.vault.snapshot();
    assert!(
        names
            .entries()
            .all(|entry| entry.path().as_str().starts_with("Bear"))
    );

    assert!(matches!(
        place.source(&[("a.md", "a")]),
        Err(SourceError::NoNotes)
    ));
}
