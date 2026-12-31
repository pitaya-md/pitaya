use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::fixture;
use crate::{
    Access, AccessLevel, AccessRule, ContentHash, DeviceId, FileState, LocalFile, PathMap, SyncOp,
    SyncPath, SyncPlan, SyncPreferences, SyncRules, SyncStatus, plan_full_sync, plan_remote_change,
    wire::{
        RemoteChange, RemoteChangeKind, RemoteFile, VaultOverview, parse_changes, parse_file_list,
    },
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    paths: Vec<String>,
    full_sync: Vec<FullSync>,
    changes: Vec<Change>,
}

#[derive(Deserialize)]
struct FullSync {
    remote: Value,
    states: Vec<State>,
    local: Vec<Local>,
    access: Value,
    preferences: SyncPreferences,
    levels: Vec<AccessLevel>,
    plan: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    file_path: String,
    local_hash: Option<ContentHash>,
    ancestor_hash: Option<ContentHash>,
    local_mtime: Option<i64>,
    local_size: Option<u64>,
    server_version: Option<u64>,
    sync_status: String,
}

#[derive(Deserialize)]
struct Local {
    path: String,
    hash: ContentHash,
    mtime: i64,
    size: u64,
}

#[derive(Deserialize)]
struct Change {
    event: Value,
    op: Option<Value>,
    metadata: Option<Value>,
}

fn path(raw: &str) -> SyncPath {
    raw.parse().unwrap()
}

fn parse_access(raw: &Value) -> Access {
    let overview = json!({ "vault": { "id": "v" }, "my_role": "viewer", "my_access": raw });
    VaultOverview::parse(overview.to_string().as_bytes())
        .unwrap()
        .access
}

fn op_as_typescript(op: &SyncOp) -> Value {
    match op {
        SyncOp::Download { path, version } => {
            json!({ "type": "download", "path": path.as_str(), "version": version })
        }
        SyncOp::Upload { path } => json!({ "type": "upload", "path": path.as_str() }),
        SyncOp::DeleteLocal { path } => json!({ "type": "delete", "path": path.as_str() }),
        SyncOp::DeleteRemote { path } => json!({ "type": "deleteRemote", "path": path.as_str() }),
        SyncOp::RenameLocal { from, to } => {
            json!({ "type": "rename", "oldPath": from.as_str(), "newPath": to.as_str() })
        }
    }
}

fn plan_as_typescript(plan: &SyncPlan) -> Value {
    let settled = plan.settled.iter().map(|settled| {
        json!({
            "path": settled.path.as_str(),
            "hash": settled.file.hash,
            "mtime": settled.file.mtime_ms,
            "size": settled.file.size,
            "version": settled.version,
        })
    });
    json!({
        "actions": plan.ops.iter().map(op_as_typescript).collect::<Vec<_>>(),
        "settled": settled.collect::<Vec<_>>(),
        "readOnlyLocal": plan.read_only.iter().map(SyncPath::as_str).collect::<Vec<_>>(),
        "decomposedRemote": plan.decomposed_remote.iter().map(SyncPath::as_str).collect::<Vec<_>>(),
        "held": plan.held.iter().map(SyncPath::as_str).collect::<Vec<_>>(),
    })
}

#[test]
fn plans_a_full_sync_like_typescript() {
    let fixture: Fixture = fixture("typescript/plan.json");
    for case in fixture.full_sync {
        let remote = parse_file_list(case.remote.to_string().as_bytes()).unwrap();
        assert!(remote.rejected.is_empty());
        let states: PathMap<FileState> = case
            .states
            .into_iter()
            .map(|state| {
                let status = match state.sync_status.as_str() {
                    "conflict" => SyncStatus::Conflict,
                    _ => SyncStatus::Synced,
                };
                let file_state = FileState {
                    local_hash: state.local_hash,
                    ancestor_hash: state.ancestor_hash,
                    local_mtime_ms: state.local_mtime,
                    local_size: state.local_size,
                    server_version: state.server_version,
                    status,
                };
                (path(&state.file_path), file_state)
            })
            .collect();
        let local: PathMap<LocalFile> = case
            .local
            .into_iter()
            .map(|local| {
                let file = LocalFile {
                    hash: local.hash,
                    mtime_ms: local.mtime,
                    size: local.size,
                };
                (path(&local.path), file)
            })
            .collect();
        let access = parse_access(&case.access);
        let levels: Vec<_> = fixture
            .paths
            .iter()
            .map(|raw| access.level(&path(raw)))
            .collect();
        assert_eq!(levels, case.levels);

        let rules = SyncRules::new(case.preferences);
        let plan = plan_full_sync(&remote.items, &states, &local, &rules, &access);
        assert_eq!(plan_as_typescript(&plan), case.plan);
    }
}

#[test]
fn plans_remote_changes_like_typescript() {
    let fixture: Fixture = fixture("typescript/plan.json");
    let rules = SyncRules::new(SyncPreferences::default());
    for case in fixture.changes {
        let changes = parse_changes(json!([case.event]).to_string().as_bytes()).unwrap();
        let planned = plan_remote_change(&changes.changes.items[0], &DeviceId::new("own"), &rules);
        assert_eq!(
            planned
                .as_ref()
                .map(|planned| op_as_typescript(&planned.op)),
            case.op
        );
        let authorship = planned.and_then(|planned| planned.authorship);
        assert_eq!(
            authorship.map(|authorship| json!({
                "createdAt": authorship.created_at,
                "createdBy": authorship.created_by,
                "lastEditedAt": authorship.last_edited_at,
                "lastEditedBy": authorship.last_edited_by,
                "lastDeviceId": authorship.last_device_id,
            })),
            case.metadata
        );
    }
}

#[test]
fn a_file_without_known_checksums_is_downloaded_instead_of_deleted_remotely() {
    let remote = parse_file_list(br#"[{ "file_path": "a.md", "version": 2 }]"#).unwrap();
    let state = FileState {
        local_hash: None,
        ancestor_hash: None,
        local_mtime_ms: None,
        local_size: None,
        server_version: Some(1),
        status: SyncStatus::Synced,
    };
    let plan = plan_full_sync(
        &remote.items,
        &PathMap::from_iter([(path("a.md"), state)]),
        &PathMap::default(),
        &SyncRules::new(SyncPreferences::default()),
        &Access::Full,
    );
    let download = SyncOp::Download {
        path: path("a.md"),
        version: 2,
    };
    assert_eq!(plan.ops, [download]);
}

const NOTE: &str = "coleção/ação.md";

fn decomposed(raw: &str) -> String {
    raw.nfd().collect()
}

fn remote_file(raw: &str) -> RemoteFile {
    let list = json!([{ "file_path": raw, "version": 2, "checksum": ContentHash::of(b"remote") }]);
    parse_file_list(list.to_string().as_bytes())
        .unwrap()
        .items
        .remove(0)
}

fn synced(content: &[u8], status: SyncStatus) -> FileState {
    FileState {
        local_hash: Some(ContentHash::of(content)),
        ancestor_hash: Some(ContentHash::of(content)),
        local_mtime_ms: None,
        local_size: None,
        server_version: Some(1),
        status,
    }
}

fn local_file(content: &[u8]) -> LocalFile {
    LocalFile {
        hash: ContentHash::of(content),
        mtime_ms: 1,
        size: 1,
    }
}

fn op_paths(op: &SyncOp) -> Vec<&SyncPath> {
    match op {
        SyncOp::Download { path, .. }
        | SyncOp::DeleteLocal { path }
        | SyncOp::DeleteRemote { path }
        | SyncOp::Upload { path } => vec![path],
        SyncOp::RenameLocal { from, to } => vec![from, to],
    }
}

#[test]
fn the_note_syncs_again_when_the_server_also_has_its_nfc_path() {
    let plan = plan_full_sync(
        &[remote_file(&decomposed(NOTE)), remote_file(NOTE)],
        &PathMap::from_iter([(path(NOTE), synced(b"remote", SyncStatus::Synced))]),
        &PathMap::from_iter([(path(NOTE), local_file(b"edited"))]),
        &SyncRules::new(SyncPreferences::default()),
        &Access::Full,
    );
    assert_eq!(plan.ops, [SyncOp::Upload { path: path(NOTE) }]);
    assert_eq!(plan.decomposed_remote, [path(&decomposed(NOTE))]);
    assert!(plan.held.is_empty());
}

#[test]
fn access_rules_match_either_spelling_and_the_deepest_one_wins() {
    let access = |folder: &str, note: &str| {
        let rule = |raw: &str, level| AccessRule {
            path: raw.to_owned(),
            level,
        };
        Access::Limited {
            base: AccessLevel::None,
            rules: vec![
                rule(folder, AccessLevel::View),
                rule(note, AccessLevel::Edit),
            ],
        }
    };
    let folder = "ãçãçãçãçãç/";
    let note = "ãçãçãçãçãç/a.md";
    for access in [
        access(&decomposed(folder), note),
        access(folder, &decomposed(note)),
    ] {
        for spelling in [path(note), path(&decomposed(note))] {
            assert_eq!(access.level(&spelling), AccessLevel::Edit);
        }
        assert_eq!(access.level(&path("ãçãçãçãçãç/b.md")), AccessLevel::View);
    }
}

#[test]
fn exclusion_patterns_match_either_spelling() {
    for pattern in ["coleção/".to_owned(), decomposed("coleção/")] {
        let rules = SyncRules::new(SyncPreferences {
            excluded_paths: vec![pattern],
            ..SyncPreferences::default()
        });
        assert!(rules.ignores_file(NOTE));
        assert!(rules.ignores_file(&decomposed(NOTE)));
    }
}

#[test]
fn remote_changes_never_touch_decomposed_paths() {
    let rules = SyncRules::new(SyncPreferences::default());
    let plan = |kind, to: &str| {
        let change = RemoteChange {
            id: None,
            kind,
            path: path(to),
            version: 3,
            actor_id: None,
            device_id: None,
            created_at: None,
        };
        plan_remote_change(&change, &DeviceId::new("own"), &rules).map(|planned| planned.op)
    };
    let old = || Some(path(&decomposed("ã.md")));
    for kind in [
        RemoteChangeKind::Created,
        RemoteChangeKind::Updated,
        RemoteChangeKind::Deleted,
        RemoteChangeKind::Renamed { from: None },
        RemoteChangeKind::Renamed { from: old() },
    ] {
        assert_eq!(plan(kind, &decomposed(NOTE)), None);
    }
    let download = SyncOp::Download {
        path: path(NOTE),
        version: 3,
    };
    assert_eq!(
        plan(RemoteChangeKind::Renamed { from: old() }, NOTE),
        Some(download)
    );
}

fn any_content() -> impl Strategy<Value = &'static [u8]> {
    prop::sample::select(vec![b"remote".as_slice(), b"base", b"edited"])
}

fn any_level() -> impl Strategy<Value = AccessLevel> {
    prop::sample::select(vec![
        AccessLevel::None,
        AccessLevel::View,
        AccessLevel::Edit,
    ])
}

proptest! {
    #[test]
    fn nothing_is_planned_for_a_decomposed_remote_path_or_the_local_file_it_holds(
        remote in prop::sample::subsequence(vec!["é.md", "ã/é.md", "a.md"], 0..=3),
        is_decomposed in prop::array::uniform3(any::<bool>()),
        states in prop::array::uniform6(prop::option::of((any_content(), any::<bool>()))),
        local in prop::array::uniform3(prop::option::of(any_content())),
        levels in prop::array::uniform2(any_level()),
    ) {
        let notes = ["é.md", "ã/é.md", "a.md"];
        let remote: Vec<_> = remote
            .iter()
            .zip(is_decomposed)
            .map(|(note, is_decomposed)| match is_decomposed {
                true => remote_file(&decomposed(note)),
                false => remote_file(note),
            })
            .collect();
        let spellings = notes.map(path).into_iter().chain(notes.map(|note| path(&decomposed(note))));
        let states: PathMap<_> = spellings
            .zip(states)
            .filter_map(|(note, state)| {
                let (content, is_conflict) = state?;
                let status = if is_conflict { SyncStatus::Conflict } else { SyncStatus::Synced };
                Some((note, synced(content, status)))
            })
            .collect();
        let local: PathMap<_> = notes
            .into_iter()
            .zip(local)
            .filter_map(|(note, content)| Some((path(note), local_file(content?))))
            .collect();
        let access = Access::Limited {
            base: levels[0],
            rules: vec![AccessRule { path: decomposed("ã/"), level: levels[1] }],
        };

        let rules = SyncRules::new(SyncPreferences::default());
        let plan = plan_full_sync(&remote, &states, &local, &rules, &access);

        let planned: Vec<_> = plan.ops.iter().flat_map(op_paths).collect();
        for file in &remote {
            let composed: String = file.path.as_str().nfc().collect();
            if composed != file.path.as_str() {
                prop_assert!(!planned.contains(&&file.path), "{:?}", plan.ops);
                prop_assert!(!planned.contains(&&path(&composed)), "{:?}", plan.ops);
                let is_readable = access.can_read(&file.path);
                prop_assert_eq!(plan.decomposed_remote.contains(&file.path), is_readable);
                prop_assert_eq!(plan.held.contains(&path(&composed)), is_readable);
            }
        }
    }
}
