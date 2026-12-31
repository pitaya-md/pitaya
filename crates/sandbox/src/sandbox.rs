//! Lets a process keep what it has open and reach nothing else of the system.
#![allow(unsafe_code)]

use std::io;

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[path = "linux.rs"]
mod platform;
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
#[path = "nothing.rs"]
mod platform;

/// Closes in the thread that calls it, for good, and with it all threads that it starts later. So
/// call it before there are others.
///
/// They still read and write what is open, use memory, start threads and end. To open a file, to ask
/// about a path, to use the network and to start or reach another program are errors.
///
/// Only Linux on x64 and ARM does this so far. Elsewhere the call does nothing.
pub fn enter() -> io::Result<()> {
    platform::enter()
}
