// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which file system holds a folder and whether it is a network share, read from the system's mount table.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::exec;

/// What sort of place a file system is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FsKind {
    /// A disk inside the machine.
    Fixed,
    /// A drive that can be unplugged.
    Removable,
    /// A memory card.
    SdCard,
    /// A share on another machine.
    Network,
    /// A disc drive.
    Optical,
    /// Memory pretending to be a disk.
    Ram,
    /// The system did not say.
    #[default]
    Unknown,
}

/// The file system holding a folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FsInfo {
    /// Lower case: ntfs, exfat, ext4, xfs, nfs, cifs, apfs...
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub fs_type: String,
    /// What sort of place it is.
    pub kind: FsKind,
    /// True when files cannot be changed there.
    #[serde(rename = "readOnly", default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The drive's root or the mount point.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mount: String,
    /// The device or share it comes from (Linux and macOS).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Windows: a drive letter for a network share. Services do not see those.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mapped: bool,
    /// Windows: named as `\\server\share`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unc: bool,
}

impl FsInfo {
    /// True for a share on another machine.
    pub fn is_network(&self) -> bool {
        self.kind == FsKind::Network
    }
}

/// Why the file system could not be read.
#[derive(Debug, thiserror::Error)]
pub enum FsError {
    /// The mount table could not be read.
    #[error("the system's list of mounted drives could not be read: {0}")]
    Table(String),
    /// The folder is in none of the mounted drives.
    #[error("the folder is not on any drive the system lists")]
    NotMounted,
}

/// File system types that live on another machine.
pub const NETWORK_TYPES: &[&str] = &[
    "nfs",
    "nfs4",
    "cifs",
    "smb",
    "smbfs",
    "smb3",
    "9p",
    "afs",
    "ceph",
    "glusterfs",
    "virtiofs",
    "davfs",
    "webdav",
    "afpfs",
    "fuse.sshfs",
    "fuse.rclone",
    "fuse.gvfsd-fuse",
    "fuse.smbnetfs",
    "fuse.s3fs",
];

/// One line of the mount table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountLine {
    /// Where it is mounted.
    pub mount: String,
    /// Its file system type, lower case.
    pub fs_type: String,
    /// The device or share.
    pub source: String,
    /// Mounted read-only.
    pub read_only: bool,
}

/// Reads one line of Linux's `/proc/self/mountinfo`.
pub fn parse_mount_line(line: &str) -> Option<MountLine> {
    let (left, right) = line.split_once(" - ")?;
    let l: Vec<&str> = left.split_whitespace().collect();
    let r: Vec<&str> = right.split_whitespace().collect();
    if l.len() < 6 || r.len() < 2 {
        return None;
    }
    let ro = l[5].split(',').any(|o| o == "ro") || r.get(2).is_some_and(|o| o.split(',').any(|o| o == "ro"));
    Some(MountLine {
        mount: unescape_mount(l[4]),
        fs_type: r[0].to_lowercase(),
        source: unescape_mount(r[1]),
        read_only: ro,
    })
}

fn under_mount(mount: &str, path: &str) -> bool {
    mount == "/"
        || mount == path
        || path.strip_prefix(mount.trim_end_matches('/')).is_some_and(|rest| rest.starts_with('/'))
}

/// The mount line that holds `path`: the one with the longest matching mount point.
pub fn find_mount(table: &str, path: &str) -> Option<MountLine> {
    let path = path.replace('\\', "/");
    let mut best: Option<MountLine> = None;
    for m in table.lines().filter_map(parse_mount_line) {
        if under_mount(&m.mount, &path) && best.as_ref().is_none_or(|b| m.mount.len() >= b.mount.len()) {
            best = Some(m);
        }
    }
    best
}

/// Undoes the `\040` style escapes the kernel puts in mount points.
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..=i + 3].iter().all(|c| (b'0'..=b'7').contains(c)) {
            let n = b[i + 1..=i + 3].iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0'));
            out.push((n & 0xff) as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads one line of macOS's `mount`: `/dev/disk3s1 on /System/Volumes/Data (apfs, local, journaled)`.
pub fn parse_mac_mount(line: &str) -> Option<(MountLine, bool)> {
    let (source, rest) = line.split_once(" on ")?;
    let (mount, opts) = rest.rsplit_once(" (")?;
    let opts: Vec<String> = opts.trim_end_matches(')').split(',').map(|o| o.trim().to_lowercase()).collect();
    let fs_type = opts.first()?.clone();
    let local = opts.iter().any(|o| o == "local");
    let read_only = opts.iter().any(|o| o == "read-only");
    Some((MountLine { mount: mount.to_string(), fs_type, source: source.to_string(), read_only }, local))
}

/// The kind of place a Linux mount is, before the block device is looked at.
pub fn kind_by_type(fs_type: &str) -> Option<FsKind> {
    if NETWORK_TYPES.contains(&fs_type) {
        Some(FsKind::Network)
    } else if fs_type == "tmpfs" || fs_type == "ramfs" {
        Some(FsKind::Ram)
    } else if fs_type == "overlay" || fs_type == "fuse-overlayfs" || fs_type == "zfs" {
        // A container's own layer, and a ZFS dataset, have no block device as their source, but live on this
        // machine's disks.
        Some(FsKind::Fixed)
    } else {
        None
    }
}

/// Reads the file system holding `path`.
pub fn fs_info(path: &Path) -> Result<FsInfo, FsError> {
    if cfg!(target_os = "linux") {
        let table = std::fs::read_to_string("/proc/self/mountinfo").map_err(|e| FsError::Table(e.to_string()))?;
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        return fs_info_from_table(&table, &real.to_string_lossy());
    }
    if cfg!(windows) {
        return windows_fs(path);
    }
    let out = exec::run("mount", &[], Duration::from_secs(10)).map_err(|e| FsError::Table(e.to_string()))?;
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    fs_info_from_mac_mount(&out.stdout, &real.to_string_lossy())
}

/// Linux: the file system of `path` according to a mount table (the block device is looked at in `/sys`).
pub fn fs_info_from_table(table: &str, path: &str) -> Result<FsInfo, FsError> {
    let m = find_mount(table, path).ok_or(FsError::NotMounted)?;
    let mut f = FsInfo {
        fs_type: m.fs_type.clone(),
        kind: FsKind::Unknown,
        read_only: m.read_only,
        mount: m.mount,
        source: m.source.clone(),
        mapped: false,
        unc: false,
    };
    if let Some(k) = kind_by_type(&m.fs_type) {
        f.kind = k;
    } else if let Some(dev) = block_device(&m.source) {
        f.kind = FsKind::Fixed;
        if dev.starts_with("mmcblk") {
            f.kind = FsKind::SdCard;
        } else if std::fs::read_to_string(format!("/sys/block/{dev}/removable")).is_ok_and(|s| s.trim() == "1") {
            f.kind = FsKind::Removable;
        }
        if dev.starts_with("sr") {
            f.kind = FsKind::Optical;
        }
    } else if m.source.starts_with("/dev/") {
        // A device the block list doesn't name, such as `/dev/root` on many virtual machines: the machine's own disk.
        f.kind = FsKind::Fixed;
    }
    Ok(f)
}

/// macOS: the file system of `path` according to the output of `mount`.
pub fn fs_info_from_mac_mount(text: &str, path: &str) -> Result<FsInfo, FsError> {
    let mut best: Option<(MountLine, bool)> = None;
    for (m, local) in text.lines().filter_map(parse_mac_mount) {
        if under_mount(&m.mount, path) && best.as_ref().is_none_or(|(b, _)| m.mount.len() >= b.mount.len()) {
            best = Some((m, local));
        }
    }
    let (m, local) = best.ok_or(FsError::NotMounted)?;
    let kind = if NETWORK_TYPES.contains(&m.fs_type.as_str()) || !local {
        FsKind::Network
    } else if m.fs_type == "cd9660" || m.fs_type == "udf" {
        FsKind::Optical
    } else if m.mount.starts_with("/Volumes/") && m.mount != "/Volumes/Macintosh HD" {
        FsKind::Removable
    } else {
        FsKind::Fixed
    };
    Ok(FsInfo {
        fs_type: m.fs_type,
        kind,
        read_only: m.read_only,
        mount: m.mount,
        source: m.source,
        mapped: false,
        unc: false,
    })
}

/// Linux: the whole disk's name (`sda`, `nvme0n1`) behind a device such as `/dev/sda1` or a mapped device.
pub fn block_device(source: &str) -> Option<String> {
    if !source.starts_with("/dev/") {
        return None;
    }
    let real = std::fs::canonicalize(source).unwrap_or_else(|_| PathBuf::from(source));
    let mut name = real.file_name()?.to_string_lossy().into_owned();
    for _ in 0..4 {
        let whole = Path::new("/sys/block").join(&name);
        if whole.exists() {
            let slaves = std::fs::read_dir(whole.join("slaves")).ok().and_then(|mut d| d.next()).and_then(Result::ok);
            match slaves {
                None => return Some(name),
                Some(s) => {
                    name = s.file_name().to_string_lossy().into_owned();
                    continue;
                }
            }
        }
        // A partition: its folder in /sys/class/block sits inside the disk's.
        let link = std::fs::canonicalize(Path::new("/sys/class/block").join(&name)).ok()?;
        name = link.parent()?.file_name()?.to_string_lossy().into_owned();
    }
    None
}

/// Windows: reads the line `DriveType|FileSystem|Access` the drive query prints.
pub fn parse_windows_drive(line: &str) -> Option<(FsKind, String, bool)> {
    let mut p = line.trim().split('|');
    let kind = match p.next()?.trim() {
        "2" => FsKind::Removable,
        "3" => FsKind::Fixed,
        "4" => FsKind::Network,
        "5" => FsKind::Optical,
        "6" => FsKind::Ram,
        _ => FsKind::Unknown,
    };
    let fs = p.next().unwrap_or("").trim().to_lowercase();
    let read_only = p.next().is_some_and(|a| a.trim() == "1");
    Some((kind, fs, read_only))
}

fn windows_fs(path: &Path) -> Result<FsInfo, FsError> {
    let text = path.to_string_lossy().into_owned();
    let unc = text.starts_with(r"\\") && !text.starts_with(r"\\?\");
    let mut f = FsInfo { unc, ..FsInfo::default() };
    if unc {
        f.kind = FsKind::Network;
        return Ok(f);
    }
    let text = text.trim_start_matches(r"\\?\");
    let letter = text.chars().next().filter(char::is_ascii_alphabetic).filter(|_| text.chars().nth(1) == Some(':'));
    let Some(letter) = letter else {
        return Err(FsError::NotMounted);
    };
    f.mount = format!("{}:\\", letter.to_ascii_uppercase());
    // Only the drive letter, checked above, goes into the script.
    let script = format!(
        "$d=Get-CimInstance Win32_LogicalDisk -Filter \"DeviceID='{}:'\"; \"$($d.DriveType)|$($d.FileSystem)|$($d.Access)\"",
        letter.to_ascii_uppercase()
    );
    let out = exec::run("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script], Duration::from_secs(15))
        .map_err(|e| FsError::Table(e.to_string()))?;
    let (kind, fs, ro) = parse_windows_drive(out.stdout.lines().next().unwrap_or("")).ok_or(FsError::NotMounted)?;
    f.kind = kind;
    f.fs_type = fs;
    f.read_only = ro;
    f.mapped = kind == FsKind::Network;
    Ok(f)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    const TABLE: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
30 22 0:27 / /mnt/media rw,relatime shared:5 - nfs4 nas:/export/media rw,vers=4.2
31 22 0:28 / /mnt/with\\040space ro,relatime - cifs //nas/share ro
32 22 0:29 / /run rw - tmpfs tmpfs rw
";

    #[test]
    fn the_longest_mount_wins() {
        let m = find_mount(TABLE, "/mnt/media/films/a.mkv").unwrap();
        assert_eq!(
            (m.mount.as_str(), m.fs_type.as_str(), m.source.as_str()),
            ("/mnt/media", "nfs4", "nas:/export/media")
        );
        assert_eq!(find_mount(TABLE, "/home/me").unwrap().mount, "/");
        assert!(find_mount(TABLE, "/mnt/mediax").unwrap().mount == "/");
        let s = find_mount(TABLE, "/mnt/with space/x").unwrap();
        assert!(s.read_only && s.fs_type == "cifs");
        assert!(parse_mount_line("garbage").is_none());
    }

    #[test]
    fn network_shares_are_told_from_disks() {
        let f = fs_info_from_table(TABLE, "/mnt/media/x").unwrap();
        assert!(f.is_network() && f.fs_type == "nfs4");
        assert_eq!(fs_info_from_table(TABLE, "/run/x").unwrap().kind, FsKind::Ram);
        assert!(fs_info_from_table("", "/x").is_err());
    }

    #[test]
    fn mac_mount_lines() {
        let text = "/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)\n/dev/disk3s5 on /System/Volumes/Data (apfs, local, journaled, protected)\n//me@nas/share on /Volumes/share (smbfs, nodev, nosuid, mounted by me)\n/dev/disk5s1 on /Volumes/STUFF (apfs, local, journaled)\n";
        assert!(fs_info_from_mac_mount(text, "/Volumes/share/a").unwrap().is_network());
        let stuff = fs_info_from_mac_mount(text, "/Volumes/STUFF/x").unwrap();
        assert_eq!((stuff.kind, stuff.fs_type.as_str()), (FsKind::Removable, "apfs"));
        let root = fs_info_from_mac_mount(text, "/usr/local").unwrap();
        assert!(root.read_only && root.kind == FsKind::Fixed);
    }

    #[test]
    fn windows_drive_lines() {
        assert_eq!(parse_windows_drive("3|NTFS|2\r\n"), Some((FsKind::Fixed, "ntfs".into(), false)));
        assert_eq!(parse_windows_drive("4|NTFS|3"), Some((FsKind::Network, "ntfs".into(), false)));
        assert!(parse_windows_drive("5|CDFS|1").unwrap().2);
    }

    #[test]
    fn mounts_without_a_device_are_named_by_type() {
        assert_eq!(kind_by_type("overlay"), Some(FsKind::Fixed));
        assert_eq!(kind_by_type("zfs"), Some(FsKind::Fixed));
        assert_eq!(kind_by_type("tmpfs"), Some(FsKind::Ram));
        assert_eq!(kind_by_type("ext4"), None);
    }

    #[test]
    fn this_machines_temp_folder_has_a_file_system() {
        let d = tempfile::tempdir().unwrap();
        // Windows may lack PowerShell in a locked-down runner; elsewhere this must work.
        match fs_info(d.path()) {
            Ok(f) => assert!(f.kind != FsKind::Unknown || cfg!(not(target_os = "linux"))),
            Err(e) if cfg!(target_os = "linux") => panic!("{e}"),
            Err(_) => {}
        }
    }
}
