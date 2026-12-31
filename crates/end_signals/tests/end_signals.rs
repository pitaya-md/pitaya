#![cfg(target_os = "linux")]

use std::process::{self, Command};

use end_signals::EndSignals;

#[test]
fn a_process_hears_that_it_should_end_and_goes_on() {
    let mut signals = EndSignals::watch().unwrap();
    let id = process::id().to_string();
    let sent = Command::new("kill").args(["-TERM", &id]).status();
    assert!(sent.unwrap().success());
    signals.wait().unwrap();
}
