//! How much memory this process uses.

use std::io;
#[cfg(target_os = "linux")]
use std::{fs::File, os::unix::fs::FileExt};

/// Keeps open what it reads, because the child opens nothing any more once it reads a PDF file.
#[cfg(target_os = "linux")]
pub(crate) struct Memory(File);

#[cfg(target_os = "linux")]
impl Memory {
    pub fn open() -> io::Result<Self> {
        File::open("/proc/self/status").map(Self)
    }

    /// In bytes.
    pub fn used(&self) -> Option<usize> {
        // The groups of the person come first, and there can be thousands.
        let (mut status, mut part) = (Vec::new(), [0; 4096]);
        loop {
            let length = self.0.read_at(&mut part, status.len() as u64).ok()?;
            if length == 0 {
                break;
            }
            status.extend_from_slice(part.get(..length)?);
        }
        let status = String::from_utf8_lossy(&status);
        let used = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?;
        let kilobytes: usize = used.trim().strip_suffix(" kB")?.parse().ok()?;
        kilobytes.checked_mul(1024)
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) struct Memory;

#[cfg(not(target_os = "linux"))]
impl Memory {
    #[expect(clippy::unnecessary_wraps, reason = "Linux can fail")]
    pub fn open() -> io::Result<Self> {
        Ok(Self)
    }

    /// In bytes.
    #[expect(clippy::unused_self, reason = "Linux needs it")]
    pub fn used(&self) -> Option<usize> {
        memory_stats::memory_stats().map(|memory| memory.physical_mem)
    }
}
