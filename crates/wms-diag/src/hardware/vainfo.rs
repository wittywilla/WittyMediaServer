// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What `vainfo` says a VA-API graphics driver can do.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::machine::exec;

/// What `vainfo` said about one device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VaInfo {
    /// The render node it was asked about.
    pub device: String,
    /// The driver's own words: `Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driver: String,
    /// VA profiles with a decoding entry point.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub decode: BTreeSet<String>,
    /// VA profiles with an encoding entry point.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub encode: BTreeSet<String>,
    /// H.264 is encoded in low-power mode only, which needs the HuC firmware for a bitrate limit.
    #[serde(rename = "lowPowerOnly", default, skip_serializing_if = "std::ops::Not::not")]
    pub low_power_only: bool,
    /// Why `vainfo` failed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// Reads `vainfo`'s list of profiles and entry points.
pub fn parse_vainfo(device: &str, out: &str) -> VaInfo {
    let mut v = VaInfo { device: device.to_string(), ..VaInfo::default() };
    let (mut slice, mut lp) = (false, false);
    for line in out.lines() {
        let line = line.trim();
        if let Some((_, d)) = line.split_once("Driver version:") {
            v.driver = d.trim().to_string();
            continue;
        }
        let Some((prof, entry)) = line.split_once(':') else { continue };
        let (prof, entry) = (prof.trim(), entry.trim());
        if !prof.starts_with("VAProfile") || !entry.starts_with("VAEntrypoint") {
            continue;
        }
        match entry {
            "VAEntrypointVLD" => {
                v.decode.insert(prof.to_string());
            }
            "VAEntrypointEncSlice" | "VAEntrypointEncSliceLP" => {
                v.encode.insert(prof.to_string());
                if prof.starts_with("VAProfileH264") {
                    if entry == "VAEntrypointEncSlice" {
                        slice = true;
                    } else {
                        lp = true;
                    }
                }
            }
            _ => {}
        }
    }
    v.low_power_only = lp && !slice;
    v
}

/// Runs `vainfo` on a render node, when it is installed.
pub fn read_vainfo(device: &str) -> VaInfo {
    let Some(path) = exec::find_on_path("vainfo") else {
        return VaInfo { device: device.to_string(), ..VaInfo::default() };
    };
    if device.is_empty() {
        return VaInfo::default();
    }
    match exec::run(&path.to_string_lossy(), &["--display", "drm", "--device", device], Duration::from_secs(15)) {
        Ok(o) => {
            let text = format!("{}{}", o.stdout, o.stderr);
            let mut v = parse_vainfo(device, &text);
            if !o.success && v.decode.is_empty() {
                v.error = last_chars(text.trim(), 300);
            }
            v
        }
        Err(e) => VaInfo { device: device.to_string(), error: e.to_string(), ..VaInfo::default() },
    }
}

/// The end of a message: its last line if it is long, cut to `n` characters.
pub fn last_chars(msg: &str, n: usize) -> String {
    let mut m = msg.trim();
    if m.chars().count() > n
        && let Some(i) = m.rfind('\n')
    {
        m = &m[i + 1..];
    }
    m.chars().take(n).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    const OUT: &str = "libva info: VA-API version 1.20.0\nvainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 24.1.0 ()\nvainfo: Supported profile and entrypoints\n      VAProfileH264Main               : VAEntrypointVLD\n      VAProfileH264Main               : VAEntrypointEncSliceLP\n      VAProfileHEVCMain               : VAEntrypointVLD\n      VAProfileNone                   : VAEntrypointVideoProc\n";

    #[test]
    fn vainfo_is_read() {
        let v = parse_vainfo("/dev/dri/renderD128", OUT);
        assert!(v.driver.starts_with("Intel iHD driver"));
        assert_eq!(v.decode.len(), 2);
        assert!(v.encode.contains("VAProfileH264Main"));
        assert!(v.low_power_only);
        let both = parse_vainfo("d", &format!("{OUT}      VAProfileH264High : VAEntrypointEncSlice\n"));
        assert!(!both.low_power_only);
        assert!(parse_vainfo("d", "").decode.is_empty());
    }

    #[test]
    fn messages_are_cut_to_their_end() {
        assert_eq!(last_chars("a\nb", 300), "a\nb");
        assert_eq!(last_chars(&format!("{}\nlast", "x".repeat(400)), 300), "last");
    }
}
