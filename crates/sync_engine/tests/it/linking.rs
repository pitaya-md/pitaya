use std::{fs, sync::Arc, thread, time::Duration};

use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretStore};
use sync::{SyncPreferences, VaultId, wire::EncryptionMode};
use sync_client::{Error as ServerError, NewVault, SystemClock, VaultFiles};
use sync_engine::{
    Engine, EngineOptions, NoOpenNotes, Phase, Sync,
    link::{self, LinkError, Server},
};
use sync_test_server::Faults;
use vault::VaultEvent;

use crate::world::{Device, SERVER, SESSIONS, World, client, vault_id};

fn engine(device: &Device, files: VaultFiles) -> Engine {
    Engine::open(EngineOptions {
        vault: device.vault().clone(),
        files,
        preferences: SyncPreferences::default(),
        notes: Box::new(NoOpenNotes),
        uploads_at_once: 4,
    })
    .unwrap()
}

#[test]
fn a_vault_moves_to_the_server_and_to_a_new_device() {
    let world = World::new();
    let mut first = world.device(0);
    for number in 0..120 {
        first.write(&format!("folder/{number}.md"), &format!("note {number}"));
    }
    let settings = first.root().join(".pitaya/sync.json");
    let from_a_phone = r#"{"config": {"future": 1}, "other": 2, "preferences": null}"#;
    fs::write(&settings, from_a_phone).unwrap();

    let official = Server::Official;
    world.server.set_faults(Faults {
        lose: 1000,
        ..Faults::default()
    });
    let unanswered = link::create(
        first.vault(),
        &first.client,
        &official,
        "Notes",
        EncryptionMode::EndToEnd,
        None,
    );
    assert!(matches!(unanswered, Err(LinkError::Server(_))));
    world.server.set_faults(Faults::default());
    let half = link::read(first.vault()).unwrap();
    assert!(!half.is_enabled);
    let managed = world.device(1);
    fs::copy(&settings, managed.root().join(".pitaya/sync.json")).unwrap();
    let mode = EncryptionMode::Managed;
    link::create(
        managed.vault(),
        &managed.client,
        &official,
        "Notes",
        mode,
        None,
    )
    .unwrap();
    let other = link::read(managed.vault()).unwrap();
    assert_ne!(
        other.vault, half.vault,
        "a private vault stands for no other"
    );

    let files = link::create(
        first.vault(),
        &first.client,
        &official,
        "Notes",
        EncryptionMode::EndToEnd,
        None,
    )
    .unwrap();
    let linked = link::read(first.vault()).unwrap();
    assert!(linked.is_enabled);
    assert_eq!(linked.vault, half.vault);
    assert_eq!(first.client.vaults().unwrap().len(), 3);
    let kept: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        (&kept["config"]["future"], &kept["other"]),
        (&1.into(), &2.into())
    );

    first.engine = Some(engine(&first, files));
    let id = linked.vault.unwrap();
    world.settle(std::slice::from_mut(&mut first));

    let mut second = world.device(1);
    second.write("folder/1.md", "note 1");
    second.write("own.md", "from the second");
    let files = link::join(second.vault(), &second.client, &official, &id).unwrap();
    second.engine = Some(engine(&second, files));
    let mut devices = [first, second];
    world.settle(&mut devices);
    assert_eq!(devices[0].tree(), devices[1].tree());
    assert_eq!(devices[0].tree().len(), 121);
    assert_eq!(devices[1].vault().recovered().unwrap().len(), 0);

    let address = SERVER.parse().unwrap();
    let again = link::open(
        &link::read(devices[1].vault()).unwrap(),
        &devices[1].client,
        &address,
    )
    .unwrap();
    assert_eq!(again.vault(), &id);
}

#[test]
fn a_change_of_server_deletes_nothing_on_either() {
    let world = World::new();
    let mut device = world.device(0);
    device.write("a.md", "a");
    device.write("b.md", "b");
    world.settle(std::slice::from_mut(&mut device));

    let other = World::new();
    let hosted = Server::SelfHosted(SERVER.parse().unwrap());
    link::join(
        device.vault(),
        &device.client,
        &Server::Official,
        &vault_id(),
    )
    .unwrap();
    link::change_server(device.vault(), &hosted).unwrap();
    let link = link::read(device.vault()).unwrap();
    assert_eq!((link.vault, link.is_enabled), (None, false));
    assert_eq!(link.server, hosted);

    let there = other.device(0);
    there
        .files()
        .upload(&"c.md".parse().unwrap(), b"c", None)
        .unwrap();
    device.delete("b.md");
    let files = link::create(
        device.vault(),
        &there.client,
        &hosted,
        "Notes",
        EncryptionMode::EndToEnd,
        None,
    )
    .unwrap();
    device.engine = Some(engine(&device, files));
    for _ in 0..10 {
        other.wait(31);
        device.tick();
    }
    assert_eq!(device.tree().len(), 1);
    assert_eq!(world.device(1).remote_tree().len(), 2);
    assert_eq!(there.remote_tree().len(), 1);
}

#[test]
fn a_vault_without_a_shared_key_says_what_is_missing() {
    let world = World::new();
    let device = world.device(0);
    let id = VaultId::new("new");
    device
        .client
        .create_vault(&NewVault {
            id: &id,
            name: "New",
            encryption_mode: EncryptionMode::EndToEnd,
            team: None,
        })
        .unwrap();
    let (invite, _) = world.server.invite(&id, crate::world::MEMBER, "editor", "");
    let member = world.device(3);
    member.client.accept_invite(&invite).unwrap();
    device.client.create_vault_key(&id).unwrap();
    let joined = link::join(member.vault(), &member.client, &Server::Official, &id);
    assert!(matches!(joined, Err(LinkError::WaitingForKey)));
    assert_eq!(link::read(member.vault()).unwrap().vault, None);
}

#[test]
fn a_running_sync_takes_events_and_stops() {
    let world = World::new();
    let mut device = world.device(0);
    let secrets = Arc::new(MemorySecrets::default());
    let session = crate::world::session(0);
    secrets.set(SERVER, &session).unwrap();
    let transport = Arc::new(world.server);
    let client = client(0, transport, secrets, Arc::new(SystemClock));
    let files = VaultFiles::new(client, vault_id(), device.key.clone());
    let sync = Sync::start(engine(&device, files)).unwrap();

    let wait_for = |sync: &Sync, is_done: &dyn Fn(&Sync) -> bool| {
        for _ in 0..200 {
            if is_done(sync) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("{:?}", sync.status());
    };
    let give_events = |sync: &Sync| {
        while let Ok(event) = device.events.try_recv() {
            let event: VaultEvent = event;
            sync.vault_changed(event);
        }
    };
    wait_for(&sync, &|sync| sync.status().phase == Phase::UpToDate);
    device.write("note.md", "text");
    give_events(&sync);
    wait_for(&sync, &|_| device.remote_tree().len() == 1);

    sync.pause();
    wait_for(&sync, &|sync| sync.status().phase == Phase::Paused);
    device.write("other.md", "text");
    give_events(&sync);
    sync.resume();
    wait_for(&sync, &|_| device.remote_tree().len() == 2);
    let log = sync.run(|engine| engine.activities(10).unwrap());
    assert!(!log.recv_blocking().unwrap().is_empty());
    let changes = sync.changes();
    drop(sync);
    while changes.recv_blocking().is_ok() {}
    device.restart();
}

#[test]
fn a_new_vault_takes_the_place_of_another_wherever_the_app_stops() {
    let new = VaultId::new("5f0c2f6e-5a07-4d0e-9d6a-3f3a0c7d2b11".to_owned());
    let mode = EncryptionMode::Managed;
    let mut stops = 0;
    for steps in 1.. {
        let world = World::new();
        let mut device = world.device(0);
        for name in ["a.md", "b.md", "gone.md"] {
            device.write(name, name);
        }
        world.settle(std::slice::from_mut(&mut device));
        link::join(
            device.vault(),
            &device.client,
            &Server::Official,
            &vault_id(),
        )
        .unwrap();
        device.write("a.md", "written before the change");
        device.delete("gone.md");
        device.engine = None;
        let (tree, before) = (device.tree(), device.remote_tree());

        let (address, mut stopped) = (SERVER.parse().unwrap(), false);
        device.fuse.light(steps);
        for _ in 0..12 {
            let done = device.attempt(|device| {
                if link::read(device.vault()).unwrap().vault == Some(vault_id()) {
                    let wanted = NewVault {
                        id: &new,
                        name: "Notes 2",
                        encryption_mode: mode,
                        team: None,
                    };
                    link::replace(device.vault(), &device.client, &vault_id(), &wanted).unwrap();
                    world.server.forget_requests();
                }
                if device.engine.is_none() {
                    let link = link::read(device.vault()).unwrap();
                    let files = link::open(&link, &device.client, &address).unwrap();
                    device.engine = Some(engine(device, files));
                }
                while let Ok(event) = device.events.try_recv() {
                    device.engine().vault_changed(&event);
                }
                device.engine().tick();
            });
            stopped |= done.is_none();
            let link = link::read(device.vault()).unwrap();
            assert!(link.is_enabled);
            assert!([Some(&vault_id()), Some(&new)].contains(&link.vault.as_ref()));
            assert_eq!(device.tree(), tree);
            world.wait(31);
        }
        device.fuse.light(0);

        assert_eq!(link::read(device.vault()).unwrap().vault, Some(new.clone()));
        let mut sent: Vec<_> = world
            .server
            .files(&new)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        sent.sort();
        assert_eq!(sent, ["a.md", "b.md"]);
        let requests = world.server.requests();
        let old = format!("/{}/", vault_id().as_str());
        let to_old: Vec<_> = requests
            .iter()
            .map(|asked| &asked.target)
            .filter(|target| target.contains(&old))
            .collect();
        assert!(to_old.is_empty(), "{to_old:?}");
        assert_eq!(world.device(1).remote_tree(), before);
        assert_eq!(device.starts(), 0);

        let link = link::read(device.vault()).unwrap();
        let there = link::open(&link, &device.client, &address).unwrap();
        let text = there.download(&"a.md".parse().unwrap(), None).unwrap();
        assert_eq!(text.bytes, b"written before the change");
        if !stopped {
            break;
        }
        stops += 1;
    }
    assert!(stops > 10);
}

#[test]
fn a_new_vault_that_the_server_refuses_changes_nothing() {
    let world = World::new();
    let mut device = world.device(0);
    device.write("a.md", "a");
    world.settle(std::slice::from_mut(&mut device));
    let (server, old) = (Server::Official, vault_id());
    link::join(device.vault(), &device.client, &server, &old).unwrap();
    let before = link::read(device.vault()).unwrap();
    let id = link::new_id();
    let new = NewVault {
        id: &id,
        name: "Notes 2",
        encryption_mode: EncryptionMode::EndToEnd,
        team: None,
    };
    world.server.set_faults(Faults {
        lose: 1000,
        ..Faults::default()
    });
    let refused = link::replace(device.vault(), &device.client, &old, &new);
    assert!(matches!(refused, Err(LinkError::Server(_))));
    assert_eq!(link::read(device.vault()).unwrap(), before);
}

#[test]
fn a_folder_of_one_person_opens_for_no_other_member() {
    let world = World::new();
    let (ada, bob) = (world.device(0), world.device(SESSIONS - 1));
    let (vault, official) = (ada.vault(), Server::Official);
    let address = SERVER.parse().unwrap();
    link::join(vault, &ada.client, &official, &vault_id()).unwrap();
    let open = |device: &Device| link::open(&link::read(vault).unwrap(), &device.client, &address);
    assert!(open(&ada).is_ok());
    let refused = open(&bob);
    assert!(matches!(
        refused,
        Err(LinkError::Server(ServerError::SignedOut))
    ));

    let file = ada.root().join(".pitaya/sync.json");
    let written = fs::read_to_string(&file).unwrap();
    let linked: serde_json::Value = serde_json::from_str(&written).unwrap();
    let person = ada.client.account().unwrap().unwrap().user_id;
    assert_eq!(
        linked["config"]["account"],
        serde_json::json!({ "userId": person.as_str(), "vaultId": vault_id().as_str() })
    );
    let mut before = linked.clone();
    let config = before["config"].as_object_mut().unwrap();
    config.remove("account");
    let mut stale = linked;
    stale["config"]["account"]["vaultId"] = "another".into();
    for unnamed in [before, stale] {
        let text = unnamed.to_string();
        fs::write(&file, &text).unwrap();
        assert_eq!(link::read(vault).unwrap().person, None);
        assert!(open(&ada).is_ok() && open(&bob).is_ok());
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}
