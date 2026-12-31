use secrets::{Keychain, SecretStore};

/// Writes to the keychain of the person who runs it, and removes the entry again.
#[test]
#[ignore = "needs the keychain of a signed-in person"]
fn the_system_keychain_keeps_and_forgets_a_secret() {
    struct Entry(Keychain);
    impl Drop for Entry {
        fn drop(&mut self) {
            self.0.delete(NAME).unwrap();
        }
    }
    const NAME: &str = "https://sync.invalid";
    let service = format!("sync-client-test-{}", std::process::id());
    let entry = Entry(Keychain::new(&service));
    assert!(entry.0.get(NAME).unwrap().is_none());
    for value in [&b"{\"one\":1}"[..], &[7; 3000]] {
        entry.0.set(NAME, value).unwrap();
        assert_eq!(entry.0.get(NAME).unwrap().unwrap().as_slice(), value);
    }
    entry.0.delete(NAME).unwrap();
    entry.0.delete(NAME).unwrap();
    assert!(entry.0.get(NAME).unwrap().is_none());
}
