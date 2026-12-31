mod collab;
mod keys;
mod plan;
mod rules;
mod wire;

use std::{fs, path::PathBuf};

use base64ct::{Base64, Encoding};
use serde::de::DeserializeOwned;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/sync")
        .join(name)
}

fn fixture<T: DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fs::read(fixture_path(name)).unwrap()).unwrap()
}

fn base64(encoded: &str) -> Vec<u8> {
    Base64::decode_vec(encoded).unwrap()
}

/// Checks that `open` accepts the intact bytes, and fails for each flipped byte and truncation.
fn opens_only_intact<T, E>(sealed: &[u8], open: impl Fn(&[u8]) -> Result<T, E>) -> T {
    for index in 0..sealed.len() {
        let mut tampered = sealed.to_vec();
        tampered[index] ^= 1;
        assert!(open(&tampered).is_err(), "accepted a change at {index}");
        assert!(open(&sealed[..index]).is_err(), "accepted {index} bytes");
    }
    match open(sealed) {
        Ok(opened) => opened,
        Err(_) => panic!("rejected the intact data"),
    }
}
