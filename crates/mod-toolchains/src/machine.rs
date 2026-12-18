//! The machine this runs on: physical memory, and the class it puts the
//! machine in, which sizes memory-hungry tools (language servers, builds).

use std::process::Command;

/// Physical memory in MB, if it can be read.
#[must_use]
pub fn physical_mb() -> Option<u64> {
    if cfg!(target_os = "linux") {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        return meminfo_total_mb(&text);
    }
    if cfg!(target_os = "macos") {
        let out = Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        return Some(bytes / (1024 * 1024));
    }
    if cfg!(windows) {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .output()
            .ok()?;
        let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        return Some(bytes / (1024 * 1024));
    }
    None
}

pub(crate) fn meminfo_total_mb(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// Machine classes by physical memory: what a JVM tool may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Up to 8 GB.
    Small,
    /// Up to 16 GB.
    Medium,
    /// Up to 32 GB.
    Large,
    /// More than 32 GB.
    Huge,
}

/// The class for `physical_mb` (unknown memory counts as medium).
#[must_use]
pub fn class(physical_mb: Option<u64>) -> Class {
    match physical_mb {
        Some(m) if m <= 8 * 1024 => Class::Small,
        None => Class::Medium,
        Some(m) if m <= 16 * 1024 => Class::Medium,
        Some(m) if m <= 32 * 1024 => Class::Large,
        Some(_) => Class::Huge,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn memory_is_read_and_classed() {
        assert_eq!(
            meminfo_total_mb("MemTotal:       16473600 kB\nMemFree: 1 kB\n"),
            Some(16_087)
        );
        assert_eq!(class(Some(8 * 1024)), Class::Small);
        assert_eq!(class(Some(16_087)), Class::Medium);
        assert_eq!(class(Some(32 * 1024)), Class::Large);
        assert_eq!(class(Some(64 * 1024)), Class::Huge);
        assert_eq!(class(None), Class::Medium);
    }
}
