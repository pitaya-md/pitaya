use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::TestAppContext;
use plugin_ui::SecretKeeper;
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretError, SecretStore};
use test_window::TestWindow;
use zeroize::Zeroizing;

use crate::support::{init, plugin, plugins, start, wait_until};

/// Counts its starts in `localStorage` and in a database, and writes both numbers to a note.
const COUNTER: &str = "
this.app.workspace.onLayoutReady(async () => {
    const asked = (request) => new Promise((done, fail) => {
        request.onsuccess = () => done(request.result)
        request.onerror = () => fail(request.error)
    })
    const starts = Number(localStorage.getItem('starts') ?? 0) + 1
    localStorage.setItem('starts', `${starts}`)
    const opening = indexedDB.open('counter', 1)
    opening.onupgradeneeded = () => opening.result.createObjectStore('numbers')
    const store = (await asked(opening)).transaction('numbers', 'readwrite').objectStore('numbers')
    const stored = ((await asked(store.get('starts'))) ?? 0) + 1
    await asked(store.put(stored, 'starts'))
    await this.app.vault.adapter.write('Starts.md', `${starts} ${stored}`)
})";

fn starts_are(expected: &str, window: &TestWindow, cx: &mut TestAppContext) {
    wait_until(expected, cx, |_| {
        window.on_disk("Starts.md").as_deref() == Some(expected)
    });
}

#[gpui::test]
fn what_a_plugin_stores_stays_until_the_plugin_is_deleted(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "Note\n")], init, cx);
    let id = start(&window, plugin("counter", COUNTER), cx);
    starts_are("1 1", &window, cx);
    wait_until("the value is on the disk", cx, |_| {
        let saved = window.on_disk(".pitaya/plugin-data/counter/storage.json");
        saved.is_some_and(|saved| saved.contains("starts"))
    });

    start(&window, plugin("counter", COUNTER), cx);
    starts_are("2 2", &window, cx);

    let plugins = plugins(&window, cx);
    let forgotten = plugins.update(cx, |plugins, cx| plugins.forget(&id, cx));
    let deleted = cx.spawn(async move |_| forgotten.await.unwrap());
    wait_until("the data is deleted", cx, |_| deleted.is_ready());

    start(&window, plugin("counter", COUNTER), cx);
    starts_are("1 1", &window, cx);
}

const SECRETS: &str = "
const { secretStorage, vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    const before = secretStorage.getSecret('api-key')
    secretStorage.setSecret('api-key', 'hidden')
    secretStorage.setSecret('old-key', 'hidden')
    secretStorage.setSecret('old-key', '')
    const names = secretStorage.listSecrets().join()
    await vault.adapter.write('Secrets.md', `${before} ${secretStorage.getSecret('api-key')} ${names}`)
})";

#[gpui::test]
fn secrets_are_in_the_keychain_and_not_in_the_vault(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], init, cx);
    start(&window, plugin("secrets", SECRETS), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Secrets.md").is_some()
    });
    let written = window.on_disk("Secrets.md");
    assert_eq!(written.as_deref(), Some("null hidden api-key"));
}

/// A keychain that is locked the first time that someone reads the key.
#[derive(Default)]
struct LockedAtFirst {
    secrets: MemorySecrets,
    is_open: AtomicBool,
}

impl SecretStore for LockedAtFirst {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        if name.ends_with("secret/api-key") && !self.is_open.swap(true, Ordering::Relaxed) {
            return Err(SecretError("it is locked".to_owned()));
        }
        self.secrets.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        self.secrets.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        self.secrets.delete(name)
    }
}

const SAVED_AS_READ: &str = "
const { secretStorage, vault, workspace } = this.app
workspace.onLayoutReady(async () => {
    secretStorage.setSecret('api-key', 'hidden')
    const before = secretStorage.getSecret('api-key')
    let refused = false
    try { secretStorage.setSecret('api-key', before ?? '') } catch { refused = true }
    const after = secretStorage.getSecret('api-key')
    secretStorage.setSecret('api-key', '')
    const deleted = secretStorage.getSecret('api-key')
    await vault.adapter.write('Secrets.md', `${before} ${refused} ${after} ${deleted}`)
})";

#[gpui::test]
fn a_secret_that_could_not_be_read_is_not_deleted(cx: &mut TestAppContext) {
    let init = |cx: &mut gpui::App| {
        init(cx);
        cx.set_global(SecretKeeper(Arc::new(LockedAtFirst::default())));
    };
    let window = TestWindow::new(&[], init, cx);
    start(&window, plugin("secrets", SAVED_AS_READ), cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Secrets.md").is_some()
    });
    let written = window.on_disk("Secrets.md");
    assert_eq!(written.as_deref(), Some("null true hidden null"));
}
