use pretty_assertions::assert_eq;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{base64, fixture};
use crate::{
    Access, AccessLevel, InvalidSyncPath, Role, SyncPath, UserId,
    wire::{
        AccountKeyRecord, BatchDecoder, BatchFrame, BatchStatus, Capabilities, Prelogin, Presence,
        RecoveryRecord, RemoteChange, RemoteChangeKind, RemoteFile, ServerError, ServerErrorKind,
        SubscriptionBlock, VaultKeyRecord, VaultOverview, WireError, parse_changes,
        parse_file_list, parse_managed_vault_key, parse_path_rules, parse_pending_vault_keys,
    },
};

#[derive(Deserialize)]
struct Case {
    payload: Value,
    parsed: Value,
}

impl Case {
    fn payload(&self) -> Vec<u8> {
        self.payload.to_string().into_bytes()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wire {
    files: Case,
    changes: Case,
    prelogin: Case,
    account_keys: Case,
    pending: Case,
    overview: Case,
    capabilities: Case,
    errors: Vec<ErrorCase>,
    batch: Batch,
}

#[derive(Deserialize)]
struct ErrorCase {
    status: u16,
    body: String,
    kind: String,
    code: Option<String>,
    detail: Option<String>,
}

#[derive(Deserialize)]
struct Batch {
    stream: String,
    frames: Vec<Value>,
}

fn file_as_typescript(file: &RemoteFile) -> Value {
    json!({
        "path": file.path.as_str(),
        "checksum": file.checksum,
        "version": file.version,
        "snapshotId": file.snapshot_id,
        "deleted": file.deleted,
        "sizeBytes": file.size,
        "contentType": file.content_type,
        "createdAt": file.created_at,
        "updatedAt": file.updated_at,
        "lastModifiedBy": file.last_modified_by,
        "lastDeviceId": file.last_device_id,
        "createdBy": file.created_by,
    })
}

fn change_as_typescript(change: &RemoteChange) -> Value {
    let (kind, old_path) = match &change.kind {
        RemoteChangeKind::Created => ("file_created", None),
        RemoteChangeKind::Updated => ("file_updated", None),
        RemoteChangeKind::Deleted => ("file_deleted", None),
        RemoteChangeKind::Renamed { from } => ("file_renamed", from.as_ref()),
        RemoteChangeKind::Unknown => ("", None),
    };
    json!({
        "id": change.id.map(|id| id.to_string()),
        "type": kind,
        "path": change.path.as_str(),
        "oldPath": old_path.map(SyncPath::as_str),
        "version": change.version,
        "actorId": change.actor_id,
        "deviceId": change.device_id,
        "createdAt": change.created_at,
    })
}

#[test]
fn parses_files_and_changes_like_typescript() {
    let wire: Wire = fixture("typescript/wire.json");
    let files = parse_file_list(&wire.files.payload()).unwrap();
    let parsed: Vec<_> = files.items.iter().map(file_as_typescript).collect();
    assert_eq!(Value::from(parsed), wire.files.parsed);

    let changes = parse_changes(&wire.changes.payload()).unwrap();
    let parsed: Vec<_> = changes
        .changes
        .items
        .iter()
        .map(change_as_typescript)
        .collect();
    assert_eq!(Value::from(parsed), wire.changes.parsed);
}

#[test]
fn parses_account_and_vault_payloads_like_typescript() {
    let wire: Wire = fixture("typescript/wire.json");

    let Prelogin::Derived { salt } = Prelogin::parse(&wire.prelogin.payload()).unwrap() else {
        panic!("the account has derived keys");
    };
    assert_eq!(json!(salt), wire.prelogin.parsed["kdfSalt"]);

    let keys = AccountKeyRecord::parse(&wire.account_keys.payload()).unwrap();
    let parsed = json!({
        "kdfVersion": keys.kdf_version,
        "kdfSalt": keys.kdf_salt,
        "publicKey": keys.public_key,
        "encryptedPrivateKey": keys.encrypted_private_key,
        "hasRecovery": keys.has_recovery,
    });
    assert_eq!(parsed, wire.account_keys.parsed);

    let pending = parse_pending_vault_keys(&wire.pending.payload()).unwrap();
    let expected = wire.pending.parsed.as_array().unwrap();
    assert_eq!(pending.items.len(), expected.len());
    for (member, expected) in pending.items.iter().zip(expected) {
        assert_eq!(json!(member.user_id), expected["userId"]);
        assert_eq!(json!(member.public_key), expected["publicKey"]);
    }

    let overview = VaultOverview::parse(&wire.overview.payload()).unwrap();
    let expected = &wire.overview.parsed;
    assert_eq!(json!(overview.vault_id), expected["vaultId"]);
    assert_eq!(overview.role, Role::Editor);
    let team_note: SyncPath = "team/a.md".parse().unwrap();
    let other_note: SyncPath = "a.md".parse().unwrap();
    assert!(overview.access.can_write(&team_note));
    assert_eq!(overview.access.level(&other_note), AccessLevel::View);
    let member = &overview.members.items[0];
    let expected = &expected["members"][0];
    assert_eq!(json!(member.user_id), expected["userId"]);
    assert_eq!(json!(member.public_key), expected["publicKey"]);
    assert_eq!(json!(member.has_key), expected["hasKey"]);
    assert_eq!(member.role, Role::Owner);

    let capabilities = Capabilities::parse(&wire.capabilities.payload()).unwrap();
    let limits = &wire.capabilities.parsed["limits"];
    let or_zero = |limit: Option<u64>| json!(limit.unwrap_or(0));
    assert_eq!(
        or_zero(capabilities.max_upload_bytes),
        limits["maxUploadBytes"]
    );
    assert_eq!(
        or_zero(capabilities.max_concurrent_uploads),
        limits["maxConcurrentUploads"]
    );
    assert_eq!(
        or_zero(capabilities.batch_max_items),
        limits["batchMaxItems"]
    );
    assert_eq!(
        or_zero(capabilities.batch_max_bytes),
        limits["batchMaxBytes"]
    );
    assert!(capabilities.collab);
}

#[test]
fn classifies_errors_like_typescript() {
    let wire: Wire = fixture("typescript/wire.json");
    for case in wire.errors {
        let error = ServerError::parse(case.status, case.body.as_bytes());
        let (kind, block) = match error.kind {
            ServerErrorKind::Transient => ("transient", None),
            ServerErrorKind::Permanent => ("permanent", None),
            ServerErrorKind::Unauthorized => ("auth", None),
            ServerErrorKind::Forbidden => ("forbidden", None),
            ServerErrorKind::Subscription(SubscriptionBlock::Required) => {
                ("subscription", Some("subscription_required"))
            }
            ServerErrorKind::Subscription(SubscriptionBlock::Expired) => {
                ("subscription", Some("subscription_expired"))
            }
        };
        assert_eq!(kind, case.kind);
        assert_eq!(block.or(error.code.as_deref()), case.code.as_deref());
        if block.is_none() {
            assert_eq!(error.detail, case.detail);
        }
        assert_eq!(error.is_version_conflict(), case.status == 409);
        assert_eq!(error.is_cursor_expired(), case.status == 410);
    }
}

fn decode(chunks: &[&[u8]]) -> Result<Vec<BatchFrame>, WireError> {
    let mut decoder = BatchDecoder::new(1024);
    let mut frames = Vec::new();
    for mut chunk in chunks.iter().copied() {
        while let Some(frame) = decoder.decode(&mut chunk)? {
            frames.push(frame);
        }
    }
    decoder.finish()?;
    Ok(frames)
}

#[test]
fn decodes_batches_like_typescript_wherever_the_response_is_cut() {
    let wire: Wire = fixture("typescript/wire.json");
    let stream = base64(&wire.batch.stream);
    let frames = decode(&[&stream]).unwrap();

    assert_eq!(frames.len(), wire.batch.frames.len());
    for (frame, expected) in frames.iter().zip(&wire.batch.frames) {
        let status = match frame.status {
            BatchStatus::Ok => "ok",
            BatchStatus::NotFound => "not_found",
            BatchStatus::Forbidden => "forbidden",
            BatchStatus::Error => "error",
        };
        assert_eq!(frame.path.as_str(), expected["path"]);
        assert_eq!(json!(frame.version), expected["version"]);
        assert_eq!(status, expected["status"]);
        assert_eq!(json!(frame.checksum), expected["checksum"]);
        assert_eq!(json!(frame.snapshot_id), expected["snapshotId"]);
        assert_eq!(json!(frame.size), expected["sizeBytes"]);
        assert_eq!(frame.body, base64(expected["body"].as_str().unwrap()));
    }

    for cut in 0..=stream.len() {
        let (start, end) = stream.split_at(cut);
        assert_eq!(decode(&[start, end]).unwrap(), frames);
    }
    let bytes: Vec<&[u8]> = stream.chunks(1).collect();
    assert_eq!(decode(&bytes).unwrap(), frames);
    assert!(matches!(
        decode(&[&stream[..stream.len() - 1]]),
        Err(WireError::Truncated)
    ));
}

#[test]
fn refuses_batch_frames_larger_than_the_limit() {
    let mut huge_body = Vec::new();
    let header = br#"{"path":"a.md","version":1,"status":"ok"}"#;
    huge_body.extend_from_slice(&(header.len() as u32).to_be_bytes());
    huge_body.extend_from_slice(header);
    huge_body.extend_from_slice(&u64::MAX.to_be_bytes());
    assert!(matches!(
        decode(&[&huge_body]),
        Err(WireError::FrameTooLarge)
    ));
    assert!(matches!(
        decode(&[&u32::MAX.to_be_bytes()]),
        Err(WireError::FrameTooLarge)
    ));
}

#[test]
fn one_bad_entry_does_not_hide_the_others() {
    let list = br#"[
        { "file_path": "../outside.md", "version": 1 },
        { "file_path": "a.md", "version": 1 },
        { "file_path": "b.md", "version": 1, "checksum": "nonsense" }
    ]"#;
    let files = parse_file_list(list).unwrap();
    assert_eq!(files.items.len(), 1);
    let rejected: Vec<_> = files
        .rejected
        .iter()
        .map(|file| file.key.as_str())
        .collect();
    assert_eq!(rejected, ["../outside.md", "b.md"]);
    assert!(matches!(files.rejected[1].reason, WireError::Hash(_)));
}

#[test]
fn missing_access_rules_are_an_error_instead_of_none() {
    assert!(parse_path_rules(b"[]").unwrap().items.is_empty());
    for answer in ["null", "{}", r#"{"rules":null}"#] {
        assert!(parse_path_rules(answer.as_bytes()).is_err());
    }
}

#[test]
fn accepts_only_paths_inside_the_vault() {
    let parse = |raw: &str| raw.parse::<SyncPath>().map(|path| path.to_string());
    for path in [
        "a.md",
        "folder/a.md",
        ".pitaya/inbox.md",
        "B: plan.md",
        "..a/b..",
        "ção.md",
    ] {
        assert_eq!(parse(path).as_deref(), Ok(path));
    }
    assert_eq!(parse(""), Err(InvalidSyncPath::Empty));
    for path in ["/a.md", "c:/a.md"] {
        assert_eq!(parse(path), Err(InvalidSyncPath::Absolute));
    }
    for path in ["..", "../a.md", "a/../../b.md", "a/./b.md", "a//b.md", "a/"] {
        assert_eq!(parse(path), Err(InvalidSyncPath::Component));
    }
    for path in ["a\\..\\b.md", "a\0.md"] {
        assert_eq!(parse(path), Err(InvalidSyncPath::Character));
    }
}

#[test]
fn unknown_access_levels_are_an_error_instead_of_no_access() {
    let parse = |access: Value| {
        let overview = json!({ "vault": { "id": "v" }, "my_role": "viewer", "my_access": access });
        VaultOverview::parse(overview.to_string().as_bytes()).map(|overview| overview.access)
    };
    assert!(parse(json!({ "all": false, "base": "comment", "rules": [] })).is_err());
    assert!(parse(json!({ "all": false })).is_err());
    assert_eq!(
        parse(json!({ "all": true, "rules": null })).unwrap(),
        Access::Full
    );
    assert_eq!(parse(Value::Null).unwrap(), Access::READ_ONLY);
}

#[test]
fn refuses_key_derivation_parameters_it_does_not_implement() {
    let parse = |json: &str| Prelogin::parse(json.as_bytes());
    assert_eq!(parse("{}").unwrap(), Prelogin::PlainPassword);
    assert!(matches!(
        parse(r#"{ "kdf_version": 1 }"#),
        Err(WireError::MissingSalt)
    ));
    let salt = "AAAAAAAAAAAAAAAAAAAAAA==";
    for unsupported in [
        json!({ "kdf_version": 2, "kdf_salt": salt }),
        json!({ "kdf_version": 1, "kdf_salt": salt, "kdf": { "memory_kib": 8 } }),
    ] {
        assert!(matches!(
            parse(&unsupported.to_string()),
            Err(WireError::UnsupportedKdf)
        ));
    }
}

#[test]
fn empty_and_missing_keys_mean_absent_and_malformed_keys_are_errors() {
    for absent in [
        r#"{ "encrypted_key": "" }"#,
        r#"{ "encrypted_key": null }"#,
        "{}",
    ] {
        let record = VaultKeyRecord::parse(absent.as_bytes()).unwrap();
        assert_eq!(record.encrypted_key, None);
    }
    assert!(VaultKeyRecord::parse(br#"{ "encrypted_key": "AQID" }"#).is_err());
    assert!(RecoveryRecord::parse(br#"{ "public_key": "AQID" }"#).is_err());

    let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let managed = parse_managed_vault_key(format!(r#"{{ "encrypted_key": "{key}" }}"#).as_bytes());
    assert_eq!(managed.unwrap().to_base64().as_str(), key);
    assert!(parse_managed_vault_key(br#"{ "encrypted_key": "" }"#).is_err());
}

#[test]
fn an_overview_tells_who_has_a_note_open() {
    let overview = json!({
        "vault": { "id": "v" },
        "my_role": "viewer",
        "presence": [
            { "user_id": "u", "file_path": "Plan.md", "can_write": true },
            { "file_path": "Later.md" },
        ],
    });
    let overview = VaultOverview::parse(overview.to_string().as_bytes()).unwrap();
    let open = Presence {
        user_id: UserId::new("u"),
        file_path: "Plan.md".to_owned(),
        can_write: true,
    };
    assert_eq!(overview.presence.items, [open]);
    assert_eq!(overview.presence.rejected.len(), 1);
}

#[test]
fn a_server_says_which_protocols_it_speaks() {
    let parsed = |protocol: serde_json::Value| {
        let answer = json!({ "product": "pitaya-sync", "features": {}, "protocol": protocol });
        Capabilities::parse(answer.to_string().as_bytes())
    };
    assert!(parsed(json!(null)).is_ok());
    assert!(parsed(json!({ "min": 1, "max": 2 })).is_ok());
    let newer = parsed(json!({ "min": 2, "max": 3 }));
    assert!(matches!(newer, Err(WireError::AppTooOld)));
    let older = parsed(json!({ "min": 0, "max": 0 }));
    assert!(matches!(older, Err(WireError::ServerTooOld)));
}
