// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Machine information for support: system name, processor, memory, graphics chips and disk room.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What a support report needs to know about the machine. Field names are the ones the 0.9 report used.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    /// `linux`, `windows` or `macos`.
    pub os: String,
    /// `x86_64`, `aarch64` and so on.
    pub arch: String,
    /// The system's own name for its version.
    pub release: String,
    /// The processor's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cpu: String,
    /// How many processors the server may use (a container's limit counts).
    pub cores: usize,
    /// Memory in megabytes (0 when not known).
    #[serde(rename = "memoryMB", default, skip_serializing_if = "is_zero")]
    pub memory_mb: u64,
    /// Memory free for programs, in megabytes (0 when not known).
    #[serde(rename = "freeMemoryMB", default, skip_serializing_if = "is_zero")]
    pub free_memory_mb: u64,
    /// Graphics chips, one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gpus: Vec<String>,
    /// True when the server runs inside a container.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub container: bool,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Reads the machine information. Reads small files, the registry's text form or the system's counters only.
pub fn read_info() -> Info {
    let (mut cpu, mut memory, mut free) = (String::new(), 0, 0);
    if let Ok(mut sys) = sysinfo::System::new() {
        sys.refresh_memory();
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
        (memory, free) = (sys.total_memory(), sys.available_memory());
    }
    Info {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        release: os_release(),
        cpu,
        cores: std::thread::available_parallelism().map_or(1, usize::from),
        memory_mb: memory >> 20,
        free_memory_mb: free >> 20,
        gpus: gpus(),
        container: in_container(),
    }
}

/// The system's name for its version, such as `Debian GNU/Linux 12 (kernel 6.1.0)`.
fn os_release() -> String {
    if cfg!(target_os = "linux") {
        let name = std::fs::read_to_string("/etc/os-release").ok().and_then(|t| pretty_name(&t)).unwrap_or_default();
        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        let kernel = kernel.trim();
        if kernel.is_empty() {
            return name;
        }
        return format!("{name} (kernel {kernel})").trim().to_string();
    }
    let name = sysinfo::System::long_os_version().or_else(|_| sysinfo::System::name()).unwrap_or_default();
    let kernel = sysinfo::System::kernel_version().unwrap_or_default();
    if cfg!(windows) && !kernel.is_empty() {
        return format!("{name} {kernel}").trim().to_string();
    }
    name
}

/// The `PRETTY_NAME` of an os-release file.
pub fn pretty_name(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim().trim_matches(['"', '\'']).to_string())
}

/// True when the server runs inside a container.
pub fn in_container() -> bool {
    Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists()
}

fn vendor_name(id: &str) -> String {
    match id.trim() {
        "0x10de" => "NVIDIA".into(),
        "0x1002" => "AMD".into(),
        "0x8086" => "Intel".into(),
        "0x14e4" => "Broadcom".into(),
        "0x1af4" => "virtual".into(),
        other => other.to_string(),
    }
}

/// Names one graphics card the way the 0.9 report did: `Intel 0x46a6 (driver i915)`.
pub fn gpu_line(vendor: &str, device: &str, driver: Option<&str>) -> String {
    let mut s = format!("{} {}", vendor_name(vendor), device.trim()).trim().to_string();
    if let Some(d) = driver.filter(|d| !d.is_empty()) {
        s.push_str(&format!(" (driver {d})"));
    }
    s
}

fn gpus() -> Vec<String> {
    if cfg!(windows) {
        let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let Ok(out) = super::exec::run("reg", &["query", key, "/s"], std::time::Duration::from_secs(10)) else {
            return Vec::new();
        };
        return parse_registry_gpus(&out.stdout);
    }
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else {
        return out;
    };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // Only whole cards: card0, card1; not card0-HDMI-A-1.
        if !name.strip_prefix("card").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let dev = e.path().join("device");
        let read = |f: &str| std::fs::read_to_string(dev.join(f)).unwrap_or_default();
        let driver = std::fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        let line = gpu_line(read("vendor").trim(), &read("device"), driver.as_deref());
        if !line.is_empty() {
            out.push(line);
        }
    }
    out.sort();
    out
}

/// Reads the display adapters from the text `reg query ... /s` prints for the display class.
pub fn parse_registry_gpus(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut desc, mut version) = (String::new(), String::new());
    let mut flush = |desc: &mut String, version: &mut String| {
        if !desc.is_empty() {
            out.push(if version.is_empty() { desc.clone() } else { format!("{desc} (driver {version})") });
        }
        desc.clear();
        version.clear();
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("HKEY_") {
            flush(&mut desc, &mut version);
        } else if let Some((name, rest)) = line.split_once("REG_SZ") {
            match name.trim() {
                "DriverDesc" => desc = rest.trim().to_string(),
                "DriverVersion" => version = rest.trim().to_string(),
                _ => {}
            }
        }
    }
    flush(&mut desc, &mut version);
    out
}

/// How much room a disk has, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskSpace {
    /// What this program may use.
    pub free: u64,
    /// The disk's size.
    pub total: u64,
}

/// Why a disk could not be measured.
#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    /// The folder is not there or cannot be looked at.
    #[error("the folder {0} could not be found: {1}")]
    Folder(String, std::io::Error),
    /// No disk holding the folder was in the system's list.
    #[error("the system did not say which disk holds {0}")]
    Unknown(String),
}

/// The room on the disk that holds `path`.
pub fn disk_usage(path: &Path) -> Result<DiskSpace, DiskError> {
    disk_at(path).map(|(_, space)| space)
}

/// The disk that holds `path`, by where it is mounted, and the room on it.
pub fn disk_at(path: &Path) -> Result<(std::path::PathBuf, DiskSpace), DiskError> {
    let real = plain(std::fs::canonicalize(path).map_err(|e| DiskError::Folder(path.display().to_string(), e))?);
    let disks = sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing().with_storage())
        .map_err(|_| DiskError::Unknown(path.display().to_string()))?;
    disks
        .iter()
        .filter(|d| real.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| (d.mount_point().to_owned(), room(&real, (d.available_space(), d.total_space()))))
        .ok_or_else(|| DiskError::Unknown(path.display().to_string()))
}

/// The room on the volume `path` is on: what is plainly free to the server, and what there is in all. The system's
/// own answer where it has one, since the disk list of macOS counts what it could clear away as free; else `listed`.
pub(crate) fn room(path: &Path, listed: (u64, u64)) -> DiskSpace {
    let (free, total) = plain_room(path).unwrap_or(listed);
    DiskSpace { free: free.min(total), total }
}

#[cfg(target_os = "macos")]
fn plain_room(path: &Path) -> Option<(u64, u64)> {
    // Not statvfs: on macOS its block counts are 32 bits.
    let s = rustix::fs::statfs(path).ok()?;
    let block = u64::from(s.f_bsize);
    Some((s.f_bavail.saturating_mul(block), s.f_blocks.saturating_mul(block)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn plain_room(path: &Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(path).ok()?;
    Some((s.f_bavail.saturating_mul(s.f_frsize), s.f_blocks.saturating_mul(s.f_frsize)))
}

#[cfg(not(unix))]
fn plain_room(_: &Path) -> Option<(u64, u64)> {
    None
}

/// A path as the disk list names its mount points. On Windows, `canonicalize` gives `\\?\C:\...` (or
/// `\\?\UNC\server\share\...`), which never starts with `C:\`.
pub(crate) fn plain(path: std::path::PathBuf) -> std::path::PathBuf {
    let Some(text) = path.to_str() else { return path };
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}").into();
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => path,
    }
}

/// Free bytes on the disk that holds `path`, or `None` when the system can't say.
pub fn free_bytes(path: &Path) -> Option<u64> {
    disk_usage(path).ok().map(|d| d.free)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_this_machine() {
        let i = read_info();
        assert!(!i.os.is_empty() && !i.arch.is_empty() && i.cores >= 1 && i.memory_mb > 0);
        let json = serde_json::to_value(&i).unwrap();
        assert!(json.get("memoryMB").is_some());
        let back: Info = serde_json::from_value(json).unwrap();
        assert_eq!(back, i);
    }

    #[test]
    fn os_release_names_are_read() {
        assert_eq!(
            pretty_name("NAME=x\nPRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"\n").as_deref(),
            Some("Debian GNU/Linux 12 (bookworm)")
        );
        assert_eq!(pretty_name("NAME=x"), None);
    }

    #[test]
    fn graphics_cards_are_named() {
        assert_eq!(gpu_line("0x8086", "0x46a6\n", Some("i915")), "Intel 0x46a6 (driver i915)");
        assert_eq!(gpu_line("0x1234", "0x1", None), "0x1234 0x1");
    }

    #[test]
    fn registry_adapters_are_read() {
        let text = "HKEY_LOCAL_MACHINE\\SYSTEM\\X\\0000\r\n    DriverDesc    REG_SZ    NVIDIA GeForce\r\n    DriverVersion    REG_SZ    31.0.1\r\n\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\X\\0001\r\n    DriverDesc    REG_SZ    Basic Display\r\n";
        assert_eq!(parse_registry_gpus(text), vec!["NVIDIA GeForce (driver 31.0.1)", "Basic Display"]);
    }

    #[test]
    fn verbatim_windows_paths_are_made_plain() {
        assert_eq!(plain(r"\\?\C:\Users\x".into()), Path::new(r"C:\Users\x"));
        assert_eq!(plain(r"\\?\UNC\box\share\x".into()), Path::new(r"\\box\share\x"));
        assert_eq!(plain("/home/x".into()), Path::new("/home/x"));
    }

    #[test]
    fn disk_room_for_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let s = disk_usage(d.path()).unwrap();
        assert!(s.total > 0 && s.free <= s.total);
        assert!(free_bytes(d.path()).is_some());
        assert!(disk_usage(&d.path().join("nope")).is_err());
        assert!(free_bytes(&d.path().join("nope")).is_none());
    }
}
