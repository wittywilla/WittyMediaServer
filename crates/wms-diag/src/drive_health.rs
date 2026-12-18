// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a drive says about itself, for the statistics (not on every system).
//!
//! Linux reads what the kernel shows anyone, macOS asks `diskutil`, Windows asks PowerShell, and where
//! `smartctl` is installed it is asked too, for the drive's own health verdict. On some systems that means
//! starting a program, which can take seconds, so this is for now and then.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::machine::exec;
use crate::machine::fsinfo::{FsInfo, block_device, fs_info};

/// What a drive said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DriveHealth {
    /// The system answered.
    pub checked: bool,
    /// What it said is a worry.
    pub bad: bool,
    /// What it said, in words.
    pub lines: Vec<String>,
    /// Why it was not checked.
    pub note: String,
}

impl DriveHealth {
    fn note(text: &str) -> Self {
        Self { note: text.to_string(), ..Self::default() }
    }
}

/// Asks the system about the drive holding `path`. A drive on another machine is that machine's to report.
pub fn read_drive_health(path: &Path) -> DriveHealth {
    let Ok(fs) = fs_info(path) else {
        return DriveHealth::note("The system couldn't say which drive this is.");
    };
    if fs.is_network() {
        return DriveHealth::note("This drive is on another machine, so it's that machine's to report.");
    }
    if cfg!(target_os = "linux") {
        linux_health(&fs)
    } else if cfg!(target_os = "macos") {
        mac_health(&fs)
    } else if cfg!(windows) {
        windows_health(path)
    } else {
        smart_or_note(None, "This system needs administrator rights to say. Not checked.")
    }
}

/// Reads what Linux shows anyone about the whole disk `dev`, under `sys_block` (`/sys/block`).
pub fn read_sysfs_health(sys_block: &Path, dev: &str) -> DriveHealth {
    let read = |rel: &str| {
        std::fs::read_to_string(sys_block.join(dev).join(rel)).map(|s| s.trim().to_string()).unwrap_or_default()
    };
    let mut r = DriveHealth { checked: true, ..DriveHealth::default() };
    let model = read("device/model");
    if !model.is_empty() {
        r.lines.push(format!("Drive: {model}"));
    }
    match read("queue/rotational").as_str() {
        "1" => r.lines.push("Kind: spinning disk".into()),
        "0" => r.lines.push("Kind: solid state".into()),
        _ => {}
    }
    let state = read("device/state");
    if !state.is_empty() {
        r.lines.push(format!("State: {state}"));
        if state != "running" && state != "live" {
            r.bad = true;
        }
    }
    for rel in ["device/hwmon", "device/device/hwmon"] {
        let Ok(dir) = std::fs::read_dir(sys_block.join(dev).join(rel)) else { continue };
        let mut found = None;
        for e in dir.flatten() {
            if let Ok(t) = std::fs::read_to_string(e.path().join("temp1_input"))
                && let Some(v) = t.trim().parse::<i64>().ok().filter(|v| *v > 0)
            {
                found = Some(v / 1000);
                break;
            }
        }
        if let Some(c) = found {
            r.lines.push(format!("Temperature: {c} °C"));
            if c >= 70 {
                r.lines.push("That's hot: check the airflow around this drive".into());
            }
            break;
        }
    }
    r
}

fn linux_health(fs: &FsInfo) -> DriveHealth {
    let Some(dev) = block_device(&fs.source) else {
        return smart_or_note(None, "This isn't a local disk the system can name. Not checked.");
    };
    let mut r = read_sysfs_health(Path::new("/sys/block"), &dev);
    match smartctl(&format!("/dev/{dev}")) {
        Some(smart) => {
            r.bad |= smart.bad;
            r.lines.extend(smart.lines);
        }
        None => {
            r.lines.push("The drive's own health records need smartctl and administrator rights, not checked".into())
        }
    }
    r
}

/// Asks `smartctl` for the drive's health verdict, `None` when it is not installed or cannot say.
fn smartctl(device: &str) -> Option<DriveHealth> {
    let path = exec::find_on_path("smartctl")?;
    let out = exec::run(&path.to_string_lossy(), &["-H", "-i", device], Duration::from_secs(15)).ok()?;
    let r = parse_smartctl(&out.stdout);
    r.checked.then_some(r)
}

fn smart_or_note(device: Option<&str>, note: &str) -> DriveHealth {
    device.and_then(smartctl).unwrap_or_else(|| DriveHealth::note(note))
}

/// Reads `smartctl -H -i`: the model, and the verdict line (`PASSED`, `FAILED!`, or `OK` for SCSI drives).
pub fn parse_smartctl(text: &str) -> DriveHealth {
    let mut r = DriveHealth::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Device Model" | "Model Number" | "Product" => r.lines.push(format!("Drive: {v}")),
            "SMART overall-health self-assessment test result" | "SMART Health Status" => {
                r.checked = true;
                r.lines.push(format!("Health: {v}"));
                let up = v.to_uppercase();
                if !(up == "PASSED" || up == "OK") {
                    r.bad = true;
                }
            }
            _ => {}
        }
    }
    if !r.checked {
        r.lines.clear();
    }
    r
}

fn mac_health(fs: &FsInfo) -> DriveHealth {
    if fs.mount.is_empty() {
        return DriveHealth::note("macOS can't say which drive this is. Not checked.");
    }
    match exec::run("diskutil", &["info", &fs.mount], Duration::from_secs(15)) {
        Ok(o) if o.success => parse_diskutil(&o.stdout),
        _ => DriveHealth::note("macOS didn't say. Not checked."),
    }
}

/// Reads `diskutil info` output.
pub fn parse_diskutil(text: &str) -> DriveHealth {
    let mut r = DriveHealth { checked: true, ..DriveHealth::default() };
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Device / Media Name" => r.lines.push(format!("Drive: {v}")),
            "Protocol" => r.lines.push(format!("Connected by: {v}")),
            "Solid State" => {
                r.lines.push(if v == "Yes" { "Kind: solid state" } else { "Kind: spinning disk" }.to_string())
            }
            "SMART Status" => {
                r.lines.push(format!("Health: {v}"));
                if v.to_lowercase().contains("fail") {
                    r.bad = true;
                }
            }
            _ => {}
        }
    }
    r
}

fn windows_health(path: &Path) -> DriveHealth {
    let text = path.to_string_lossy();
    let letter = text.chars().next().filter(char::is_ascii_alphabetic).filter(|_| text.chars().nth(1) == Some(':'));
    let Some(letter) = letter else {
        return DriveHealth::note("Windows can't say which drive this is. Not checked.");
    };
    // Only the drive letter, checked just above, goes into this script.
    let script = format!(
        "$ErrorActionPreference='Stop';$n=(Get-Partition -DriveLetter {} | Get-Disk).Number;Get-PhysicalDisk | Where-Object {{$_.DeviceId -eq \"$n\"}} | ForEach-Object {{\"$($_.FriendlyName)`t$($_.MediaType)`t$($_.HealthStatus)`t$($_.OperationalStatus)`t$($_.BusType)\"}}",
        letter.to_ascii_uppercase()
    );
    match exec::run("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script], Duration::from_secs(15)) {
        Ok(o) if o.success => parse_windows_health(&o.stdout),
        _ => DriveHealth::note("Windows didn't say: it needs administrator rights, not checked."),
    }
}

/// Reads the script's tab-separated line: name, media type, health, operational status, bus.
pub fn parse_windows_health(text: &str) -> DriveHealth {
    for line in text.replace('\r', "").lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() < 5 {
            continue;
        }
        let (name, media, health, op, bus) = (p[0], p[1], p[2], p[3], p[4]);
        let h = health.to_lowercase();
        let o = op.to_lowercase();
        let bad = (!h.is_empty() && h != "healthy" && h != "0")
            || (!o.is_empty() && !o.contains("ok") && o != "online" && o != "2");
        return DriveHealth {
            checked: true,
            bad,
            lines: vec![
                format!("Drive: {name}"),
                format!("Kind: {media} on {bus}"),
                format!("Health: {health}"),
                format!("Status: {op}"),
            ],
            note: String::new(),
        };
    }
    DriveHealth::note(
        "Windows has nothing to say about this drive: it's common for USB drives, and needs administrator rights for more. Not checked.",
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn windows_lines() {
        let ok = parse_windows_health("Samsung SSD\tSSD\tHealthy\tOK\tNVMe\r\n");
        assert!(ok.checked && !ok.bad && ok.lines[1] == "Kind: SSD on NVMe");
        assert!(parse_windows_health("X\tHDD\tWarning\tOK\tSATA").bad);
        assert!(parse_windows_health("X\tHDD\tHealthy\tDegraded\tSATA").bad);
        let none = parse_windows_health("\r\n");
        assert!(!none.checked && none.note.contains("nothing to say"));
    }

    #[test]
    fn diskutil_lines() {
        let t = "   Device / Media Name:       APPLE SSD AP0512Q\n   Protocol:                  Apple Fabric\n   Solid State:               Yes\n   SMART Status:              Verified\n";
        let r = parse_diskutil(t);
        assert!(r.checked && !r.bad);
        assert_eq!(
            r.lines,
            vec!["Drive: APPLE SSD AP0512Q", "Connected by: Apple Fabric", "Kind: solid state", "Health: Verified"]
        );
        assert!(parse_diskutil("SMART Status: Failing").bad);
    }

    #[test]
    fn smartctl_verdicts() {
        let ok =
            parse_smartctl("Device Model:     WDC WD40\nSMART overall-health self-assessment test result: PASSED\n");
        assert!(ok.checked && !ok.bad && ok.lines.len() == 2);
        assert!(parse_smartctl("SMART overall-health self-assessment test result: FAILED!").bad);
        assert!(!parse_smartctl("SMART Health Status: OK").bad);
        assert!(!parse_smartctl("Smartctl open device: /dev/sda failed: Permission denied").checked);
    }

    #[test]
    fn sysfs_files_are_read() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("sda");
        std::fs::create_dir_all(b.join("device/hwmon/hwmon3")).unwrap();
        std::fs::create_dir_all(b.join("queue")).unwrap();
        std::fs::write(b.join("device/model"), "Some Drive \n").unwrap();
        std::fs::write(b.join("queue/rotational"), "1\n").unwrap();
        std::fs::write(b.join("device/state"), "running\n").unwrap();
        std::fs::write(b.join("device/hwmon/hwmon3/temp1_input"), "72000\n").unwrap();
        let r = read_sysfs_health(d.path(), "sda");
        assert!(r.checked && !r.bad);
        assert_eq!(
            r.lines,
            vec![
                "Drive: Some Drive",
                "Kind: spinning disk",
                "State: running",
                "Temperature: 72 °C",
                "That's hot: check the airflow around this drive"
            ]
        );
        std::fs::write(b.join("device/state"), "offline\n").unwrap();
        assert!(read_sysfs_health(d.path(), "sda").bad);
    }

    #[test]
    fn a_folder_on_this_machine_gets_an_answer_or_a_reason() {
        let d = tempfile::tempdir().unwrap();
        let r = read_drive_health(d.path());
        assert!(r.checked || !r.note.is_empty());
        let missing = read_drive_health(&d.path().join("missing"));
        assert!(missing.checked || !missing.note.is_empty());
    }
}
